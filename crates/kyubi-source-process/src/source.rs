//! Pulled Source events over the existing bounded process session. No WAL ownership.
use super::{Error, Host, Session};
use async_trait::async_trait;
use futures_util::FutureExt;
use kyubi_adapter_contract::{
    adapter_source::{SourceFailure, WireChannel, WireEvent},
    connection_setup::SetupDraft,
};
use kyubi_core::{
    BoxFuture, BoxStream, ChannelId, DataGap, DeviceId, GapCause, MonoNs, RawReading, RunId,
    Source, SourceChannel, SourceError, SourceEvent, SourceQuality, TimestampMs,
};
use std::{
    collections::{BTreeMap, VecDeque},
    num::NonZeroU64,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::time::Instant;

/// Host-owned pacing captured by the caller. Neither duration has a library default.
#[derive(Clone, Copy)]
pub struct Polling {
    /// Delay after polling reads or empty subscription pulls, milliseconds.
    pub interval_ms: NonZeroU64,
    /// Delay before reconnect after transient failure or exhausted admission, milliseconds.
    pub reconnect_ms: NonZeroU64,
    /// Shared source-wide outage evidence interval, milliseconds.
    pub outage_heartbeat_ms: NonZeroU64,
}

/// One approved settings revision for a running worker ("settings N").
pub struct Revision {
    /// The revision's digest; the sealed record names it.
    pub selected: kyubi_core::Hash32,
    /// The complete new settings.
    pub settings: SetupDraft,
    /// Applied (`true` when the session reconnected for it), or the reason it
    /// was refused, in which case the previous revision stays in effect.
    pub done: tokio::sync::oneshot::Sender<Result<bool, String>>,
}

/// Existing Source port implemented by a reviewed read-only installed process.
pub struct ProcessSource {
    retry: super::retry::Retry,
    initial_failure: Option<(super::retry::Class, String)>,
    position: Arc<Mutex<Option<kyubi_core::source_position::SourcePosition>>>,
    awaiting: Option<String>,
    host: Host,
    device: DeviceId,
    settings: SetupDraft,
    wires: Vec<WireChannel>,
    channels: Vec<SourceChannel>,
    run: RunId,
    polling: Polling,
    read_policy: Option<kyubi_adapter_contract::installed_sources::SourcePolicy>,
    reads: u64,
    session: Option<Session>,
    mono: Instant,
    started: TimestampMs,
    prior: BTreeMap<ChannelId, TimestampMs>,
    lifecycle: Option<kyubi_core::source_lifecycle::SourceLifecycle>,
    observer: Option<std::sync::Arc<dyn kyubi_adapter_contract::operations::LinkObserver>>,
    alarms: Option<(kyubi_core::LogId, std::sync::Arc<dyn kyubi_core::AlarmSink>)>,
    revisions: Option<tokio::sync::mpsc::Receiver<Revision>>,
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

pub(crate) fn failure(error: Error) -> SourceError {
    // A failure the package explained is classified as the failure it explains.
    enum Class {
        Incompatible(String),
        Unsupported,
        Expired,
        Crashed,
        Configuration,
        Connect,
    }
    let class = match error.cause() {
        Error::Compatibility(cause) => Class::Incompatible(cause.clone()),
        Error::Rejected(SourceFailure::Unsupported) => Class::Unsupported,
        Error::Rejected(SourceFailure::IdentityExpired) => Class::Expired,
        Error::Io | Error::Timeout => Class::Crashed,
        Error::Configuration
        | Error::Position(_)
        | Error::Launch
        | Error::Protocol
        | Error::Budget
        | Error::Phase
        | Error::Rejected(
            SourceFailure::Uncertain
            | SourceFailure::Budget
            | SourceFailure::Configuration
            | SourceFailure::MalformedDocument
            | SourceFailure::Authentication
            | SourceFailure::TrustRequired,
        ) => Class::Configuration,
        _ => Class::Connect,
    };
    match class {
        Class::Incompatible(cause) => match error {
            Error::Said(_, said) => SourceError::IncompatibleVersion(said),
            _ => SourceError::IncompatibleVersion(cause),
        },
        Class::Unsupported => SourceError::Unsupported,
        Class::Expired => SourceError::ClientCertificateExpired(Box::new(error)),
        Class::Crashed => SourceError::ProcessCrashed(Box::new(error)),
        Class::Configuration => SourceError::Configuration(Box::new(error)),
        Class::Connect => SourceError::Connect(Box::new(error)),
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
            || [
                polling.interval_ms,
                polling.reconnect_ms,
                polling.outage_heartbeat_ms,
            ]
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
            retry: Default::default(),
            initial_failure: None,
            position: Arc::new(Mutex::new(None)),
            awaiting: None,
            host,
            device,
            settings,
            wires,
            channels,
            run,
            polling,
            read_policy: None,
            reads: 0,
            session: None,
            mono: Instant::now(),
            started: wall()?,
            prior: BTreeMap::new(),
            observer: None,
            lifecycle: None,
            alarms: None,
            revisions: None,
        })
    }

    fn retryable(&self, error: SourceError) -> SourceError {
        if self.host.controls.is_some() && !self.retry.stopped() && error.is_terminal() {
            SourceError::MalformedData(Box::new(error))
        } else {
            error
        }
    }
    /// Capture the last WAL-verified token; no separate persisted bookmark.
    pub fn with_position(
        mut self,
        position: Option<kyubi_core::source_position::SourcePosition>,
    ) -> Result<Self, SourceError> {
        if let Some(value) = &position {
            if value.device != self.device {
                return Err(failure(Error::Configuration));
            }
            kyubi_core::source_position::validate_token(
                &value.token,
                self.host
                    .package
                    .manifest
                    .position_bytes
                    .ok_or_else(|| failure(Error::Configuration))?
                    .get(),
            )
            .map_err(|e| SourceError::Configuration(e.into()))?;
        }
        self.position = Arc::new(Mutex::new(position));
        Ok(self)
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
    /// Bind lifecycle evidence to host-captured provenance, never package data.
    pub fn with_lifecycle(
        mut self,
        lifecycle: Option<kyubi_core::source_lifecycle::SourceLifecycle>,
    ) -> Self {
        self.lifecycle = lifecycle;
        self
    }

    /// Take approved settings revisions while running: each is applied to the
    /// open session between reads and sealed as "connection on revision at time".
    pub fn with_revisions(mut self, revisions: tokio::sync::mpsc::Receiver<Revision>) -> Self {
        self.revisions = Some(revisions);
        self
    }

    /// Observe actual session health independently of changing values or historical gaps.
    pub fn with_link_observer(
        mut self,
        observer: std::sync::Arc<dyn kyubi_adapter_contract::operations::LinkObserver>,
    ) -> Self {
        self.observer = Some(observer);
        self
    }
    fn link(&self, state: kyubi_adapter_contract::operations::LinkState) {
        if let Some(observer) = &self.observer {
            observer.link(state);
        }
    }

    /// Pace reads by the captured policy: its onboarding interval for the first
    /// reads of this connection, never faster than the read cap, then the normal rate.
    ///
    /// # Errors
    /// The device read gate is unusable.
    pub fn with_read_policy(
        mut self,
        policy: kyubi_adapter_contract::installed_sources::SourcePolicy,
    ) -> Result<Self, SourceError> {
        self.read_policy = Some(policy);
        self.polling.interval_ms = self.read_interval()?;
        Ok(self)
    }
    /// The interval after the reads completed so far, also set on the shared device gate.
    fn read_interval(&self) -> Result<NonZeroU64, SourceError> {
        let Some(policy) = &self.read_policy else {
            return Ok(self.polling.interval_ms);
        };
        let floor = self
            .host
            .controls
            .map_or(NonZeroU64::MIN, |controls| controls.min_read_interval_ms);
        let interval = policy.read_interval(floor, self.reads);
        if let Some(gate) = &self.host.read_gate {
            gate.set(interval).map_err(failure)?;
        }
        Ok(interval)
    }
    /// Count a completed read; the first read after onboarding logs the return to the normal rate.
    fn completed_read(&mut self) -> Result<(), SourceError> {
        self.reads = self.reads.saturating_add(1);
        let interval = self.read_interval()?;
        if interval != self.polling.interval_ms {
            tracing::info!(
                source = %self.device,
                reads = self.reads,
                interval_ms = interval.get(),
                "onboarding read ended; normal read rate resumed"
            );
            self.polling.interval_ms = interval;
        }
        Ok(())
    }

    /// Bind source diagnostics to the host's log/device scope and existing sink.
    pub fn with_alarms(
        mut self,
        log: kyubi_core::LogId,
        sink: std::sync::Arc<dyn kyubi_core::AlarmSink>,
    ) -> Self {
        self.alarms = Some((log, sink));
        self
    }

    fn notice(
        &self,
        notice: kyubi_adapter_contract::adapter_source::SourceNotice,
    ) -> Option<SourceError> {
        use kyubi_adapter_contract::adapter_source::SourceNotice;
        use kyubi_core::AlarmKind;
        let kind = match notice {
            SourceNotice::ConnectionFailure {} => {
                return Some(SourceError::Connect(
                    "Source reported a transient connection failure".into(),
                ));
            }
            SourceNotice::IdentityExpired {} => {
                return Some(SourceError::ClientCertificateExpired(
                    "Source identity expired".into(),
                ));
            }
            SourceNotice::AlarmOverflow { count } => {
                return Some(SourceError::Receive(
                    format!("Source diagnostic delivery overflow: {count} notices not delivered")
                        .into(),
                ));
            }
            SourceNotice::ServerCertificateRejected { thumbprint, file } => {
                AlarmKind::ServerCertificateRejected { thumbprint, file }
            }
            SourceNotice::ClientCertificateExpiring { file, not_after } => {
                AlarmKind::ClientCertificateExpiring { file, not_after }
            }
            SourceNotice::ClientCertificateExpired { file, not_after } => {
                AlarmKind::ClientCertificateExpired { file, not_after }
            }
        };
        if let Some((log, sink)) = &self.alarms {
            match wall() {
                Ok(raised_at) => sink.raise(kyubi_core::Alarm {
                    kind,
                    location: kyubi_core::AlarmSite::Device {
                        log: log.clone(),
                        device: self.device.clone(),
                    },
                    raised_at,
                }),
                Err(error) => return Some(error),
            }
        }
        None
    }
}

impl ProcessSource {
    /// Convenience discovery uses its own owned session, never the live session.
    pub async fn browse(&mut self) -> Result<Vec<SourceChannel>, SourceError> {
        let mut session = self.host.start().await.map_err(failure)?;
        session
            .open_for(
                self.device.clone(),
                self.settings.clone(),
                Vec::new(),
                kyubi_adapter_contract::adapter_source::SourcePurpose::Browse,
            )
            .await
            .map_err(failure)?;
        let page = session.browse(None).await.map_err(failure);
        let closed = session.close().await.map_err(failure);
        let (channels, next) = page?;
        closed?;
        if next.is_some() {
            return Err(SourceError::Browse(
                "use paged discovery; partial results refused".into(),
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
}

struct Running<'a> {
    source: &'a mut ProcessSource,
    shutdown: BoxFuture<'static, ()>,
    pending: VecDeque<Result<SourceEvent, SourceError>>,
    last_seen: BTreeMap<ChannelId, TimestampMs>,
    next: Instant,
    outages: Arc<Mutex<super::outage::Outages>>,
    stopping: bool,
    finished: bool,
}
impl Running<'_> {
    fn elapsed(&self) -> u64 {
        u64::try_from(self.source.mono.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
    fn lifecycle(
        &mut self,
        transition: kyubi_core::source_lifecycle::SourceTransition,
    ) -> Result<(), SourceError> {
        if let Some(mut event) = self.source.lifecycle.clone() {
            event.at = wall()?;
            event.transition = transition;
            self.pending.push_back(Ok(SourceEvent::Lifecycle(event)));
        }
        Ok(())
    }
    fn gaps(&mut self) -> Result<(), SourceError> {
        self.gaps_for(GapCause::Disconnected)
    }
    fn gaps_for(&mut self, cause: GapCause) -> Result<(), SourceError> {
        let detected_at = wall()?;
        if matches!(cause, GapCause::Disconnected | GapCause::Silence) {
            let elapsed = self.elapsed();
            let channels = self.source.channels.iter().map(|channel| {
                (
                    channel.id(),
                    self.last_seen
                        .get(&channel.id())
                        .copied()
                        .unwrap_or(self.source.started),
                )
            });
            let (gaps, since) = {
                let mut outages = self.outages.lock().map_err(|_| {
                    SourceError::Configuration("source outage state unavailable".into())
                })?;
                let gaps = outages.loss(cause, detected_at, elapsed, channels);
                (gaps, outages.since())
            };
            self.pending
                .extend(gaps.into_iter().map(|gap| Ok(SourceEvent::Gap(gap))));
            if let Some(observer) = &self.source.observer {
                observer.outage_since(since);
            }
        } else {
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
                    lost: None,
                })));
            }
        }
        Ok(())
    }
    fn accept(&mut self, batch: super::Batch) -> Result<(), SourceError> {
        if batch.issue.is_none() && batch.link == kyubi_adapter_contract::operations::LinkState::Up
        {
            self.source.retry.recovered();
            if let Some(observer) = &self.source.observer {
                observer.retry(None, None);
            }
        }
        let pending_before = self.pending.len();
        let position = batch.position.clone();
        self.source.link(batch.link);
        let at = wall()?;
        let nanos = u64::try_from(self.source.mono.elapsed().as_nanos())
            .map_err(|_| SourceError::Configuration("monotonic receive clock exhausted".into()))?;
        let explicit_loss = batch.events.iter().any(|event| match event {
            WireEvent::Loss { .. } => true,
            WireEvent::Gap { cause, .. } => matches!(
                GapCause::from_code(*cause),
                Some(GapCause::Disconnected | GapCause::Silence)
            ),
            _ => false,
        });
        let mut loss_reported = false;
        for event in batch.events {
            match event {
                WireEvent::Loss { cause } => {
                    self.gaps_for(
                        GapCause::from_code(cause).ok_or_else(|| failure(Error::Protocol))?,
                    )?;
                    loss_reported = true;
                }
                WireEvent::Notice { notice } => {
                    if matches!(
                        notice,
                        kyubi_adapter_contract::adapter_source::SourceNotice::ConnectionFailure {}
                    ) && !explicit_loss
                    {
                        self.gaps()?;
                        loss_reported = true;
                    }
                    if let Some(error) = self.source.notice(notice) {
                        self.pending.push_back(Err(error));
                    }
                }
                WireEvent::Gap {
                    channel,
                    cause,
                    last_seen_ms,
                    detected_at_ms,
                } => {
                    let channel = channel
                        .source_channel(&self.source.device)
                        .map_err(|_| failure(Error::Protocol))?;
                    let cause =
                        GapCause::from_code(cause).ok_or_else(|| failure(Error::Protocol))?;
                    if matches!(cause, GapCause::Disconnected | GapCause::Silence) {
                        if !loss_reported {
                            self.gaps_for(cause)?;
                            loss_reported = true;
                        }
                        continue;
                    }
                    self.pending.push_back(Ok(SourceEvent::Gap(DataGap {
                        channel: channel.id(),
                        cause,
                        last_seen: TimestampMs::new(last_seen_ms),
                        detected_at: TimestampMs::new(detected_at_ms),
                        lost: None,
                    })));
                }
                WireEvent::Reading { selected, sample } => {
                    let selected = selected
                        .source_channel(&self.source.device)
                        .map_err(|_| failure(Error::Protocol))?;
                    let channel = sample
                        .channel
                        .source_channel(&self.source.device)
                        .map_err(|_| failure(Error::Protocol))?;
                    self.last_seen.insert(selected.id(), at);
                    let transition = if sample.quality.is_none_or(|quality| {
                        kyubi_core::QualityClass::from_code(quality)
                            == Some(kyubi_core::QualityClass::Good)
                    }) {
                        self.outages
                            .lock()
                            .map_err(|_| {
                                SourceError::Configuration("source outage state unavailable".into())
                            })?
                            .reading(selected.id())
                    } else {
                        None
                    };
                    if let Some(transition) = transition {
                        self.lifecycle(transition)?;
                        if let Some(observer) = &self.source.observer {
                            observer.outage_since(None);
                        }
                    }
                    self.pending.push_back(Ok(SourceEvent::Reading(RawReading {
                        channel,
                        payload: sample.payload.into(),
                        run: self.source.run,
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
        if let Some(token) = position {
            let events = self
                .pending
                .split_off(pending_before)
                .into_iter()
                .collect::<Result<Vec<_>, _>>()?;
            let origin = self
                .source
                .lifecycle
                .as_ref()
                .ok_or_else(|| {
                    SourceError::Configuration(
                        "Replayable sources require host ownership provenance".into(),
                    )
                })?
                .origin;
            let position = kyubi_core::source_position::SourcePosition {
                device: self.source.device.clone(),
                origin,
                token: token.clone(),
                at,
            };
            self.source.awaiting = Some(token);
            self.pending
                .push_back(Ok(SourceEvent::Batch { events, position }));
        }
        if batch.finished && (!self.stopping || batch.issue.is_some()) {
            self.fail(
                failure(Error::Rejected(
                    batch.issue.unwrap_or(SourceFailure::Disconnected),
                )),
                !loss_reported,
            );
        }
        Ok(())
    }
    fn failed(&mut self, error: SourceError) {
        self.fail(error, true);
    }
    fn fail(&mut self, error: SourceError, report_loss: bool) {
        let error = self.source.retryable(error);
        self.source.link(
            if error.is_terminal() || matches!(error, SourceError::MalformedData(_)) {
                kyubi_adapter_contract::operations::LinkState::Failed
            } else {
                kyubi_adapter_contract::operations::LinkState::Down
            },
        );
        self.source.session = None;
        if report_loss && let Err(clock) = self.gaps() {
            self.pending.push_back(Err(clock));
            self.stopping = true;
        }
        self.stopping |= error.is_terminal();
        let class = super::retry::Class::of(&error);
        let cause = diagnostic(&error);
        self.pending.push_back(Err(error));
        self.schedule(class, &cause);
    }
    fn schedule(&mut self, class: super::retry::Class, cause: &str) {
        let mut wait = self.source.polling.reconnect_ms.get();
        if let Some(policy) = self.source.host.controls {
            match self.source.retry.plan(
                class,
                &RetryClock(self.source.mono),
                policy,
                self.source.polling.reconnect_ms,
            ) {
                Some(plan) => {
                    wait = plan.wait;
                    self.next = self.source.mono + plan.deadline;
                    let next_try = wall()
                        .ok()
                        .and_then(|at| {
                            i64::try_from(wait)
                                .ok()
                                .and_then(|ms| at.get().checked_add(ms))
                        })
                        .map(TimestampMs::new);
                    if let Some(observer) = &self.source.observer {
                        observer.retry(Some(cause), next_try);
                    }
                    if plan.record_failed
                        && let Some(next_try) = next_try
                        && let Err(error) = self.lifecycle(
                            kyubi_core::source_lifecycle::SourceTransition::ReadFailed { next_try },
                        )
                    {
                        self.pending.push_back(Err(error));
                        self.stopping = true;
                    }
                }
                None => {
                    self.stopping = true;
                    if class == super::retry::Class::Crash {
                        let message = format!(
                            "Source crash restart limit ({} per hour) reached; source stopped",
                            policy.restart_limit_per_hour
                        );
                        if let Some(observer) = &self.source.observer {
                            observer.retry(Some(&message), None);
                        }
                        self.pending
                            .push_back(Err(SourceError::Configuration(message.into())));
                    } else if let Some(observer) = &self.source.observer {
                        observer.retry(Some(cause), None);
                    }
                }
            }
        }
        if self.source.host.controls.is_some() {
            return;
        }
        match Instant::now().checked_add(Duration::from_millis(wait)) {
            Some(next) => self.next = next,
            None => {
                self.pending.push_back(Err(SourceError::Configuration(
                    "source pacing is out of range".into(),
                )));
                self.stopping = true;
            }
        }
    }
}

#[async_trait]
impl Source for ProcessSource {
    fn seal_observer(&self) -> Option<Arc<dyn kyubi_core::source_position::SealObserver>> {
        self.host.package.manifest.position_bytes.map(|_| {
            Arc::new(PositionReceipt {
                position: self.position.clone(),
                device: self.device.clone(),
                origin: self.lifecycle.as_ref().map(|e| e.origin),
            }) as Arc<dyn kyubi_core::source_position::SealObserver>
        })
    }
    async fn connect(&mut self) -> Result<(), SourceError> {
        if let Some(policy) = self.host.controls
            && !self.retry.before_connect(&RetryClock(self.mono))
        {
            let message = format!(
                "Source crash restart limit ({} per hour) reached; source stopped",
                policy.restart_limit_per_hour
            );
            self.link(kyubi_adapter_contract::operations::LinkState::Failed);
            if let Some(observer) = &self.observer {
                observer.retry(Some(&message), None);
            }
            return Err(SourceError::Configuration(message.into()));
        }
        self.link(kyubi_adapter_contract::operations::LinkState::Connecting);
        self.session = None;
        let connected = async {
            let mut session = self.host.start().await.map_err(failure)?;
            let resume = self
                .position
                .lock()
                .map_err(|_| failure(Error::Configuration))?
                .as_ref()
                .map(|p| p.token.clone());
            session.resume_from(resume).map_err(failure)?;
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
                self.initial_failure = None;
                let link = session.link();
                if let Some(observer) = &self.observer {
                    observer.versions(session.peer_versions());
                }
                self.session = Some(session);
                self.link(link);
                Ok(())
            }
            Err(error) => {
                let error = self.retryable(error);
                self.initial_failure = Some((super::retry::Class::of(&error), diagnostic(&error)));
                self.link(if error.is_terminal() {
                    kyubi_adapter_contract::operations::LinkState::Failed
                } else {
                    kyubi_adapter_contract::operations::LinkState::Down
                });
                Err(error)
            }
        }
    }

    fn run(
        &mut self,
        shutdown: BoxFuture<'static, ()>,
    ) -> BoxStream<'_, Result<SourceEvent, SourceError>> {
        let disconnected = self.session.is_none();
        let prior = self.prior.clone();
        let outages = Arc::new(Mutex::new(super::outage::Outages::new(
            self.polling.outage_heartbeat_ms,
        )));
        let timer_outages = outages.clone();
        let lifecycle = self.lifecycle.clone();
        let mono = self.mono;
        let interval = self.polling.outage_heartbeat_ms;
        let mut state = Running {
            source: self,
            shutdown,
            pending: VecDeque::new(),
            last_seen: prior,
            next: Instant::now(),
            outages,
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
        if state.source.host.controls.is_some()
            && let Some((class, cause)) = state.source.initial_failure.take()
        {
            state.schedule(class, &cause);
        }
        let events: BoxStream<'_, Result<SourceEvent, SourceError>> = Box::pin(
            futures_util::stream::unfold(state, |mut state| async move {
                loop {
                    if let Some(event) = state.pending.pop_front() {
                        return Some((event, state));
                    }
                    if let Some(expected) = state.source.awaiting.take() {
                        let sealed = state.source.position.lock().ok().and_then(|p| p.clone());
                        if sealed.as_ref().is_none_or(|p| p.token != expected) {
                            state.finished = true;
                            return Some((
                                Err(SourceError::Configuration(
                                    "Source batch has no durable sealing receipt".into(),
                                )),
                                state,
                            ));
                        }
                        if let Some(session) = state.source.session.as_mut()
                            && let Err(error) = session.sealed_through(expected).await
                        {
                            state.failed(failure(error));
                            continue;
                        }
                    }
                    if state.finished {
                        return None;
                    }
                    if !state.stopping && (&mut state.shutdown).now_or_never().is_some() {
                        state.stopping = true;
                    }
                    if state.stopping {
                        if let Some(session) = state.source.session.as_mut()
                            && session.needs_drain()
                        {
                            if session.phase == super::Phase::Open
                                && let Err(error) = session.stop_intake().await
                            {
                                state.failed(failure(error));
                                continue;
                            }
                            let batch = session.read_events().await;
                            match batch {
                                Ok(batch) => {
                                    if let Err(error) = state.accept(batch) {
                                        state.failed(error);
                                    }
                                }
                                Err(error) => state.failed(failure(error)),
                            }
                            continue;
                        }
                        state.finished = true;
                        if let Some(mut session) = state.source.session.take()
                            && matches!(
                                session.phase,
                                super::Phase::Ready | super::Phase::Open | super::Phase::Drained
                            )
                            && let Err(error) = session.close().await
                        {
                            state
                                .source
                                .link(kyubi_adapter_contract::operations::LinkState::Failed);
                            return Some((Err(failure(error)), state));
                        }
                        state
                            .source
                            .link(kyubi_adapter_contract::operations::LinkState::Closed);
                        return None;
                    }
                    tokio::select! { biased;
                        () = &mut state.shutdown => { state.stopping = true; continue; },
                        () = tokio::time::sleep_until(state.next) => {},
                    }
                    if state.source.session.is_none() {
                        let connected = tokio::select! { biased;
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
                            Some(Ok(())) => {}
                        }
                    }
                    let Some(session) = state.source.session.as_mut() else {
                        continue;
                    };
                    if let Some(revision) = state
                        .source
                        .revisions
                        .as_mut()
                        .and_then(|revisions| revisions.try_recv().ok())
                    {
                        match session
                            .apply_settings(
                                revision.selected.to_string(),
                                revision.settings.clone(),
                            )
                            .await
                        {
                            Ok(Ok(reconnected)) => {
                                state.source.settings = revision.settings;
                                if let Some(template) = state.source.lifecycle.as_mut() {
                                    template.selected = revision.selected;
                                }
                                if let Err(error) = state.lifecycle(
                                    kyubi_core::source_lifecycle::SourceTransition::Revised,
                                ) {
                                    let _ = revision.done.send(Err(error.to_string()));
                                    state.failed(error);
                                    continue;
                                }
                                let _ = revision.done.send(Ok(reconnected));
                            }
                            Ok(Err(refused)) => {
                                let _ = revision.done.send(Err(refused.reason));
                            }
                            Err(error) => {
                                let _ = revision.done.send(Err(error.to_string()));
                                state.failed(failure(error));
                                continue;
                            }
                        }
                        continue;
                    }
                    let Some(session) = state.source.session.as_mut() else {
                        continue;
                    };
                    // A subscription may already hold admitted events in its package queue;
                    // finish its bounded exchange before requesting intake stop. A current-value
                    // snapshot retains its existing cancellation/reap behavior.
                    let streaming = session.needs_drain();
                    let read = if streaming {
                        Some(session.read_events().await)
                    } else {
                        tokio::select! { biased;
                            result = session.read_events() => Some(result),
                            () = &mut state.shutdown => None,
                        }
                    };
                    let Some(read) = read else {
                        state.stopping = true;
                        continue;
                    };
                    if (&mut state.shutdown).now_or_never().is_some() {
                        state.stopping = true;
                    }
                    match read {
                        Err(error) => state.failed(failure(error)),
                        Ok(batch) => {
                            if let Err(error) = state.source.completed_read() {
                                state.failed(error);
                                continue;
                            }
                            state.next = if streaming && !batch.events.is_empty() {
                                Instant::now()
                            } else {
                                match later(state.source.polling.interval_ms) {
                                    Ok(next) => next,
                                    Err(error) => {
                                        state.failed(error);
                                        continue;
                                    }
                                }
                            };
                            if let Err(error) = state.accept(batch) {
                                state.failed(error);
                            }
                        }
                    }
                }
            }),
        );
        Box::pin(futures_util::stream::unfold(
            (events, timer_outages, lifecycle),
            move |(mut events, outages, lifecycle)| async move {
                use futures_util::StreamExt;
                loop {
                    let due = match outages.lock() {
                        Ok(state) => state
                            .next()
                            .and_then(|ms| mono.checked_add(Duration::from_millis(ms))),
                        Err(_) => {
                            return Some((
                                Err(SourceError::Configuration(
                                    "source outage state unavailable".into(),
                                )),
                                (events, outages.clone(), lifecycle),
                            ));
                        }
                    };
                    tokio::select! {
                        ()=tokio::time::sleep_until(due.unwrap_or_else(||Instant::now()+Duration::from_millis(interval.get()))),if due.is_some()=>{
                            let elapsed=u64::try_from(mono.elapsed().as_millis()).unwrap_or(u64::MAX);
                            let transition=match outages.lock() {
                                Ok(mut state)=>state.heartbeat(elapsed),
                                Err(_)=>return Some((Err(SourceError::Configuration("source outage state unavailable".into())),(events,outages.clone(),lifecycle))),
                            };
                            if let (Some(transition),Some(mut event))=(transition,lifecycle.clone()) {
                                match wall() { Ok(at)=>event.at=at,Err(error)=>return Some((Err(error),(events,outages,lifecycle))), }
                                event.transition=transition;
                                return Some((Ok(SourceEvent::Lifecycle(event)),(events,outages,lifecycle)));
                            }
                        },
                        event=events.next()=>return event.map(|event|(event,(events,outages,lifecycle))),
                    }
                }
            },
        ))
    }
}

struct PositionReceipt {
    position: Arc<Mutex<Option<kyubi_core::source_position::SourcePosition>>>,
    device: DeviceId,
    origin: Option<kyubi_core::Hash32>,
}
impl kyubi_core::source_position::SealObserver for PositionReceipt {
    fn sealed(
        &self,
        position: kyubi_core::source_position::SourcePosition,
    ) -> Result<(), SourceError> {
        if position.device != self.device || self.origin != Some(position.origin) {
            return Err(failure(Error::Configuration));
        }
        *self
            .position
            .lock()
            .map_err(|_| failure(Error::Configuration))? = Some(position);
        Ok(())
    }
}

struct RetryClock(Instant);
impl kyubi_retry::Clock for RetryClock {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }
}
fn diagnostic(error: &SourceError) -> String {
    let mut parts = vec![error.to_string()];
    let mut cause = std::error::Error::source(error);
    while let Some(error) = cause {
        parts.push(error.to_string());
        cause = error.source();
    }
    parts.join(": ")
}
