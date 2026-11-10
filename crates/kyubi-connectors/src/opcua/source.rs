//! The OPC UA source: the `Source` port for one device (ADR 0007,
//! ADR 0008 "Session, reconnect and subscriptions" and "Gaps").
//!
//! `run` spawns a driver task that owns the session. The library's session
//! events are polled by a second task, because every service call needs
//! them polled while it waits; it forwards connection changes over a small
//! bounded channel, and the time of the last publish response and of the
//! last sign of life through watches, which never block.
//!
//! - **Getting a session.** One attempt at a time (`ReadOnlySession::connect`),
//!   retried with exponential backoff and jitter. Once a session exists, the
//!   library reconnects it by itself; our transport adds the jitter there.
//! - **Disconnected gaps**, one per monitored channel (every configured
//!   channel before the first subscription): when the connection is lost or
//!   cannot be made, again every `gap_heartbeat` while down, and a closing
//!   one on reconnect. Each runs from the channel's last reading.
//! - **On a new session** the old subscription is gone on the server: it is
//!   deleted locally, what it still holds is handed over, and a new one is
//!   created, resolving every channel by namespace URI again. **On a
//!   reactivated session** the subscription still exists, and publishing is
//!   restarted (finding 4).
//! - **The stall watchdog.** No publish response, data or keep-alive, for
//!   (accepted keep-alive count + configured margin) publishing intervals, and at least
//!   `timeouts.dead_session`, while connected: a Silence gap per monitored
//!   channel and a publish trigger. After the configured consecutive windows the
//!   subscription is deleted and created again. Latency under the
//!   dead-session bound therefore never counts as a stall.
//! - **A dead session** (ADR 0013). Nothing heard from a connected session
//!   (no publish response, no successful keep-alive) for
//!   `timeouts.dead_session`: it is dropped without deleting its
//!   subscription or closing it, `Disconnected` gaps start from each
//!   channel's last reading, and a new session is set up. Deleting or
//!   creating a subscription waits no longer than that either.
//! - **The client certificate** (ADR 0013, step 11). Checked against the
//!   wall clock while a session runs: `ClientCertificateExpiring` within the
//!   captured warning horizon; at the expiry `ClientCertificateExpired`, the
//!   session is closed and `Disconnected` gaps start. No session is opened
//!   with an expired certificate; each attempt reads it again, so a
//!   replaced one is picked up without a restart.
//! - **Shutdown.** Stops taking data, closes the session (bounded by
//!   `timeouts.session_close_ms`), waits for its events to end, hands over everything
//!   received, records a closing gap per channel from its last value
//!   (`Disconnected` if the connection was down, `Downtime` otherwise), and
//!   ends the stream.

use kyubi_core::operations::{LinkObserver, LinkState};
use std::collections::HashMap;
use std::future::poll_fn;
use std::path::Path;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;

use async_trait::async_trait;
use futures_core::Stream;
use kyubi_core::{
    Alarm, AlarmKind, AlarmSink, AlarmSite, BoxFuture, BoxStream, ChannelAddress, ChannelId,
    DataGap, DeviceId, EdgeId, GapCause, HistorySupport, LogId, RunId, Source, SourceChannel,
    SourceError, SourceEvent, TimestampMs,
};
use opcua::client::{SessionActivity, SessionConnectMode, SessionPollResult, SubscriptionActivity};
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;

use super::backfill::BackfillChannel;
use super::backfill_hub::BackfillHub;
use super::backoff::Backoff;
use super::browse::browse;
use super::certificate::ClientCertificate;
use super::config::OpcUaDevice;
use super::history_support::HistoryCapabilities;
use super::session::{ReadOnlySession, SessionError, SessionEvents};
use super::subscription::DeviceSubscription;
use crate::clock::Clock;

/// The OPC UA connector for one device.
pub struct OpcUaSource {
    device: Arc<OpcUaDevice>,
    edge: EdgeId,
    run: RunId,
    clock: Arc<dyn Clock>,
    /// A session set up by [`connect`](Source::connect), for `run`.
    session: Option<(ReadOnlySession, SessionEvents)>,
    /// Restart publishing after a reactivated session (finding 4). Only a
    /// test turns it off, to show the watchdog recovers on its own.
    trigger_on_reactivation: bool,
    /// Watch for stalls. Only a test turns it off, to show that a
    /// subscription the server ended is replaced without it.
    watchdog: bool,
    /// Raises the rejected-certificate alarm, once per device.
    certificate_alarm: CertificateAlarm,
    /// Values a session dropped as dead still delivered; discarded.
    late_values: Arc<AtomicU64>,
    /// Where each channel's data ended in an earlier run, from the log
    /// (ADR 0007, "Downtime gaps"); see [`OpcUaSource::with_last_seen`].
    earlier: HashMap<ChannelId, TimestampMs>,
    /// Where the backfill task of this device finds the session (ADR 0015).
    hub: Option<Arc<BackfillHub>>,
    /// Nonblocking observability callback before closing a session.
    close_observer: Option<Arc<dyn Fn() + Send + Sync>>,
    link_observer: Option<Arc<dyn LinkObserver>>,
}

/// Raises `ServerCertificateRejected` the first time the device's server
/// certificate is rejected, and never again for this connector: the device
/// sends nothing until a human acts, and one critical alarm says so (ADR
/// 0008, "Security"). Later rejections are logged.
#[derive(Clone)]
struct CertificateAlarm {
    sink: Arc<dyn AlarmSink>,
    site: AlarmSite,
    clock: Arc<dyn Clock>,
    raised: Arc<AtomicBool>,
    /// The client certificate alarms raised so far, by the certificate's
    /// expiry: each is raised once per certificate (ADR 0013, step 11).
    client: Arc<Mutex<ClientRaised>>,
}

/// The expiry, RFC 3339, of the client certificate each alarm was last
/// raised for.
#[derive(Debug, Default)]
struct ClientRaised {
    expiring: Option<String>,
    expired: Option<String>,
}

impl CertificateAlarm {
    /// Raises the alarm if `error` is a rejected server certificate or an
    /// expired client certificate and it was not raised before.
    fn on(&self, error: &SessionError) {
        match error {
            SessionError::ServerCertificateUntrusted { thumbprint, file } => {
                if self.raised.swap(true, Ordering::Relaxed) {
                    return;
                }
                self.raise(AlarmKind::ServerCertificateRejected {
                    thumbprint: thumbprint.clone(),
                    file: file.display().to_string(),
                });
            }
            SessionError::ClientCertificateExpired { cert, not_after } => {
                self.client_expired(cert, not_after);
            }
            _ => {}
        }
    }

    /// Raises `ClientCertificateExpiring` for `cert`, once.
    fn client_expiring(&self, cert: &ClientCertificate) {
        if self.first(|raised| &mut raised.expiring, &cert.not_after_text) {
            self.raise(AlarmKind::ClientCertificateExpiring {
                file: cert.cert.display().to_string(),
                not_after: cert.not_after_text.clone(),
            });
        }
    }

    /// Raises `ClientCertificateExpired` for the certificate `cert`, valid
    /// until `not_after`, once.
    fn client_expired(&self, cert: &Path, not_after: &str) {
        if self.first(|raised| &mut raised.expired, not_after) {
            self.raise(AlarmKind::ClientCertificateExpired {
                file: cert.display().to_string(),
                not_after: not_after.to_owned(),
            });
        }
    }

    /// Records `not_after` in the slot `slot` picks; whether it is new.
    fn first(
        &self,
        slot: impl FnOnce(&mut ClientRaised) -> &mut Option<String>,
        not_after: &str,
    ) -> bool {
        let mut raised = self.client.lock().unwrap_or_else(PoisonError::into_inner);
        let last = slot(&mut raised);
        if last.as_deref() == Some(not_after) {
            return false;
        }
        *last = Some(not_after.to_owned());
        true
    }

    fn raise(&self, kind: AlarmKind) {
        self.sink.raise(Alarm {
            kind,
            site: self.site.clone(),
            raised_at: self.clock.wall(),
        });
    }
}

impl std::fmt::Debug for OpcUaSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpcUaSource")
            .field("device", &self.device.id)
            .field("edge", &self.edge)
            .finish_non_exhaustive()
    }
}

impl OpcUaSource {
    /// A connector for `device`, on edge `edge`, stamping readings with
    /// `run` and `clock`. A rejected server certificate is raised on
    /// `alarms`, at the device, in the edge's raw log.
    pub fn new(
        device: OpcUaDevice,
        edge: EdgeId,
        run: RunId,
        clock: Arc<dyn Clock>,
        alarms: Arc<dyn AlarmSink>,
    ) -> Self {
        let certificate_alarm = CertificateAlarm {
            sink: alarms,
            site: AlarmSite::Device {
                log: LogId::raw(edge.clone()),
                device: device.id.clone(),
            },
            clock: clock.clone(),
            raised: Arc::new(AtomicBool::new(false)),
            client: Arc::default(),
        };
        Self {
            device: Arc::new(device),
            edge,
            run,
            clock,
            session: None,
            trigger_on_reactivation: true,
            watchdog: true,
            certificate_alarm,
            late_values: Arc::new(AtomicU64::new(0)),
            earlier: HashMap::new(),
            hub: None,
            close_observer: None,
            link_observer: None,
        }
    }

    /// Optional nonblocking session/keep-alive health observations; no value inference.
    pub fn with_link_observer(mut self, observer: Arc<dyn LinkObserver>) -> Self {
        self.link_observer = Some(observer);
        self
    }

    /// Calls a nonblocking observer before session close, including failed
    /// or expired sessions. The callback must not block or panic.
    pub fn with_close_observer(mut self, observer: Arc<dyn Fn() + Send + Sync>) -> Self {
        self.close_observer = Some(observer);
        self
    }

    /// Shares the session, its nodes and history support with a backfill
    /// task (ADR 0015): published after every (re)subscribe, withdrawn when
    /// the connection is lost.
    pub fn with_backfill_hub(mut self, hub: Arc<BackfillHub>) -> Self {
        self.hub = Some(hub);
        self
    }

    /// Tells the connector where each channel's data ended in an earlier
    /// run: the time of the channel's last record in the log. When `run`
    /// starts, its first event for each such channel is a `Downtime` gap
    /// from that time to the start (ADR 0007, "Downtime gaps"). Channels
    /// not given, or whose time is not before the start, get none.
    pub fn with_last_seen(mut self, last_seen: HashMap<ChannelId, TimestampMs>) -> Self {
        self.earlier = last_seen;
        self
    }

    /// For tests only: do not restart publishing after a reactivated
    /// session, so that the library's bug (ADR 0008, finding 4) shows, and
    /// the stall watchdog alone must recover.
    #[doc(hidden)]
    pub fn without_reactivation_trigger_for_tests(mut self) -> Self {
        self.trigger_on_reactivation = false;
        self
    }

    /// For tests only: no stall watchdog, so that a subscription the server
    /// ended (ADR 0008, finding 18) can only be replaced because the server
    /// said so.
    #[doc(hidden)]
    pub fn without_watchdog_for_tests(mut self) -> Self {
        self.watchdog = false;
        self
    }

    /// Values sampled before their session was dropped as dead that
    /// arrived after it, so far: late answers of a slow server, discarded
    /// because the session's gaps already cover them. Each drop that has
    /// any also logs a warning. A counter for the metrics endpoint (M4b).
    pub fn late_values_discarded(&self) -> Arc<AtomicU64> {
        self.late_values.clone()
    }
}

/// How a failure to set up a session is handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Failure {
    /// The network or the server: try again.
    Transient,
    /// Configuration a human must look at, which may change on the server
    /// side (no matching endpoint): reported, and tried again.
    Report,
    /// Configuration on our side (certificates, password file): reported,
    /// and the connector cannot go on.
    Fatal,
}

fn classify(error: &SessionError) -> Failure {
    match error {
        SessionError::MissingClientCertificate { .. }
        | SessionError::PasswordFile { .. }
        | SessionError::UserCertificate { .. }
        | SessionError::TemporaryCertificateFolder { .. } => Failure::Fatal,
        SessionError::Service {
            service: "client setup" | "read policy",
            ..
        } => Failure::Fatal,
        SessionError::PasswordEnv { .. } | SessionError::CertificateStore { .. } => Failure::Fatal,
        // An operator may trust the certificate, or the server may get a
        // valid one: tried again, so the connector recovers without a
        // restart.
        SessionError::NoMatchingEndpoint { .. }
        | SessionError::ServerCertificateUntrusted { .. }
        | SessionError::ServerCertificateExpired { .. }
        | SessionError::ServerCertificateHostname { .. }
        | SessionError::ServerCertificateInvalid { .. }
        // Tried again, so a replaced certificate is picked up without a
        // restart (ADR 0013, step 11).
        | SessionError::ClientCertificateExpired { .. } => Failure::Report,
        SessionError::TimedOut { .. }
        | SessionError::Unexpected { .. }
        | SessionError::Service { .. } => Failure::Transient,
    }
}

/// The error a failed connection is reported as: an expired client
/// certificate keeps its own type, anything else is a connect failure.
fn source_error(error: SessionError) -> SourceError {
    match error {
        SessionError::ClientCertificateExpired { .. } => {
            SourceError::ClientCertificateExpired(Box::new(error))
        }
        other => SourceError::Connect(Box::new(other)),
    }
}

impl OpcUaSource {
    /// Browses the device with its own short session, and suggests a
    /// channel for each Variable found.
    pub async fn browse(&mut self) -> Result<Vec<SourceChannel>, SourceError> {
        let browse_error = |e: Box<dyn std::error::Error + Send + Sync>| SourceError::Browse(e);
        let (session, events) = ReadOnlySession::connect(&self.device, &self.edge)
            .await
            .map_err(|e| browse_error(Box::new(e)))?;
        let (control_tx, mut control) = self.device.read_limits.control_channel();
        let (publish_tx, _) = watch::channel(Instant::now());
        let (heard_tx, _) = watch::channel(Instant::now());
        let poller = tokio::spawn(poll_events(
            events,
            control_tx,
            publish_tx,
            heard_tx,
            self.link_observer.clone(),
        ));
        let connected = tokio::time::timeout(self.device.timeouts.session, async {
            while let Some(change) = control.recv().await {
                if let Change::Connected(_) = change {
                    return true;
                }
            }
            false
        })
        .await;
        let report = match connected {
            Ok(true) => browse(
                &session,
                &self.device.browse,
                self.device.read_limits.browse_options(),
            )
            .await
            .map_err(|e| browse_error(Box::new(e))),
            _ => Err(browse_error(
                format!(
                    "not connected to {} within {:?}",
                    self.device.endpoint.as_str(),
                    self.device.timeouts.session
                )
                .into(),
            )),
        };
        let _ = session.close().await;
        poller.abort();
        let report = report?;
        Ok(report
            .variables
            .into_iter()
            .filter_map(|v| {
                Some(SourceChannel {
                    device: self.device.id.clone(),
                    adapter: "opcua".into(),
                    address: ChannelAddress::new(v.node.to_string()).ok()?,
                    encoding: v.suggested,
                })
            })
            .collect())
    }
}

#[async_trait]
impl Source for OpcUaSource {
    /// Makes the first attempt to set up the session. A failure a human
    /// must fix is an error; a network failure is not, since
    /// [`run`](Source::run) keeps trying and records gaps meanwhile.
    async fn connect(&mut self) -> Result<(), SourceError> {
        if let Some(observer) = &self.link_observer {
            observer.link(LinkState::Connecting);
        }
        match ReadOnlySession::connect(&self.device, &self.edge).await {
            Ok(session) => {
                self.session = Some(session);
                Ok(())
            }
            Err(e) => {
                if let Some(observer) = &self.link_observer {
                    observer.link(LinkState::Down);
                }
                self.certificate_alarm.on(&e);
                match classify(&e) {
                    Failure::Transient => {
                        tracing::warn!(device = %self.device.id, error = %e, "cannot connect yet; run keeps trying");
                        Ok(())
                    }
                    // Our own configuration (certificates, password file, client
                    // setup): the connector cannot go on until a human fixes it.
                    Failure::Fatal => Err(SourceError::Configuration(Box::new(e))),
                    Failure::Report => Err(source_error(e)),
                }
            }
        }
    }

    fn run(
        &mut self,
        shutdown: BoxFuture<'static, ()>,
    ) -> BoxStream<'_, Result<SourceEvent, SourceError>> {
        self.package_stream(shutdown)
    }
}

impl OpcUaSource {
    // The existing driver owns all state behind the receiver. The native
    // package can retain that receiver without another queue or a borrowed
    // self-referential stream; the public Source lifecycle remains unchanged.
    pub(super) fn package_stream(
        &mut self,
        shutdown: BoxFuture<'static, ()>,
    ) -> BoxStream<'static, Result<SourceEvent, SourceError>> {
        let (out, events) = self.device.read_limits.output_channel();
        let started = self.clock.wall();
        let driver = Driver {
            device: self.device.clone(),
            edge: self.edge.clone(),
            run: self.run,
            clock: self.clock.clone(),
            out,
            channels: self
                .device
                .channels
                .iter()
                .map(|c| c.source_channel(&self.device.id).id())
                .collect(),
            gap_channels: Vec::new(),
            last_seen: HashMap::new(),
            started,
            down: None,
            trigger_on_reactivation: self.trigger_on_reactivation,
            watchdog: self.watchdog,
            certificate_alarm: self.certificate_alarm.clone(),
            late_values: self.late_values.clone(),
            earlier: self.earlier.clone(),
            history: HistoryCapabilities::default(),
            hub: self.hub.clone(),
            close_observer: self.close_observer.clone(),
            link_observer: self.link_observer.clone(),
            backfill_tags: Vec::new(),
        };
        tokio::spawn(driver.drive(self.session.take(), shutdown));
        Box::pin(Events { events })
    }
}

/// The stream `run` returns: what the driver sends.
struct Events {
    events: mpsc::Receiver<Result<SourceEvent, SourceError>>,
}

impl Stream for Events {
    type Item = Result<SourceEvent, SourceError>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.events.poll_recv(cx)
    }
}

/// A connection change, from the event poller.
#[derive(Debug, Clone, Copy)]
enum Change {
    /// Connected; `true` for a new session, `false` for a reactivated one.
    Connected(bool),
    /// The connection was lost; the library is reconnecting.
    Lost,
}

/// Polls the session's events until they end. Never waits on the driver
/// for publish responses or keep-alives; waits for it only on connection
/// changes. `heard` is the last sign of life: a connect, a publish
/// response, or a successful keep-alive.
async fn poll_events(
    mut events: SessionEvents,
    control: mpsc::Sender<Change>,
    publish: watch::Sender<Instant>,
    heard: watch::Sender<Instant>,
    observer: Option<Arc<dyn LinkObserver>>,
) {
    while let Some(event) = poll_fn(|cx| Pin::new(&mut events).poll_next(cx)).await {
        if let Some(observer) = &observer {
            match &event {
                Ok(SessionPollResult::ConnectionLost(_)) | Err(_) => observer.link(LinkState::Down),
                Ok(SessionPollResult::Reconnected(_))
                | Ok(SessionPollResult::Subscription(SubscriptionActivity::Publish))
                | Ok(SessionPollResult::SessionActivity(SessionActivity::KeepAliveSucceeded)) => {
                    observer.link(LinkState::Up)
                }
                _ => {}
            }
        }
        let change = match event {
            Ok(SessionPollResult::Reconnected(mode)) => {
                heard.send_replace(Instant::now());
                Some(Change::Connected(matches!(
                    mode,
                    SessionConnectMode::NewSession(_)
                )))
            }
            Ok(SessionPollResult::ConnectionLost(status)) => {
                tracing::warn!(%status, "OPC UA connection lost");
                Some(Change::Lost)
            }
            Ok(SessionPollResult::Subscription(SubscriptionActivity::Publish)) => {
                let now = Instant::now();
                publish.send_replace(now);
                heard.send_replace(now);
                None
            }
            Ok(SessionPollResult::SessionActivity(SessionActivity::KeepAliveSucceeded)) => {
                heard.send_replace(Instant::now());
                None
            }
            Ok(_) => None,
            Err(status) => {
                tracing::warn!(%status, "the OPC UA session ended");
                None
            }
        };
        if let Some(change) = change
            && control.send(change).await.is_err()
        {
            // The driver is gone; keep polling so the session can close.
        }
    }
}

/// A session dropped as dead, with what still reads from it.
struct Dropped {
    session: ReadOnlySession,
    poller: tokio::task::JoinHandle<()>,
    subscription: Option<DeviceSubscription>,
    control: mpsc::Receiver<Change>,
    /// When it was dropped, by our wall clock.
    at: TimestampMs,
}

/// Reads what a session dropped as dead still delivers, for up to
/// `within`, so that late values are counted, not lost unseen: values the
/// server sampled before the drop. They are not handed over: the session's
/// gaps already cover them. We ask nothing of the session (its library
/// still sends its own publish requests while it is read); reading stops
/// at once if its connection is lost or comes back.
async fn drain(dropped: Dropped, within: Duration, late_values: Arc<AtomicU64>, device: DeviceId) {
    let Dropped {
        session,
        mut poller,
        mut subscription,
        mut control,
        at: dropped_at,
    } = dropped;
    let until = Instant::now() + within;
    let mut late = 0u64;
    loop {
        tokio::select! {
            () = tokio::time::sleep_until(until) => break,
            _ = &mut poller => break,
            change = control.recv() => match change {
                Some(Change::Lost | Change::Connected(_)) | None => break,
            },
            event = next_event(&mut subscription) => match event {
                // Sampled while the session still counted as alive, by the
                // server's clock; what it sampled later is not late, and the
                // new session or the gaps see to it.
                Some(SourceEvent::Reading(r)) if r.t_origin.is_none_or(|t| t <= dropped_at) => {
                    late += 1;
                }
                Some(_) => {}
                None => break,
            },
        }
    }
    poller.abort();
    drop(session);
    if late > 0 {
        late_values.fetch_add(late, Ordering::Relaxed);
        tracing::warn!(
            device = %device,
            late,
            "values sampled before the session was dropped as dead arrived after it; discarded (its gaps cover them)"
        );
    }
}

/// The consumer dropped the stream.
struct Closed;

/// Whether the session answered a request to create a subscription.
enum Answer {
    /// It answered: the subscription exists, or the server refused it and
    /// it is tried again later.
    Answered,
    /// No answer within `timeouts.connect`, or the session went dead while
    /// waiting: the connection is dead even if its socket is open (packets
    /// dropped silently), so the session is replaced.
    Unanswered,
}

/// The step `serve` takes after a resubscribe.
fn after_resubscribe(result: Result<Answer, Closed>) -> Result<(), Served> {
    match result {
        Ok(Answer::Answered) => Ok(()),
        Ok(Answer::Unanswered) => Err(Served::Unresponsive),
        Err(Closed) => Err(Served::Stop),
    }
}

/// How serving one session ended.
enum Served {
    /// Shutdown, or the consumer is gone: the driver ends.
    Stop,
    /// The session's events ended: get a new session.
    SessionEnded,
    /// The session does not answer (packets dropped silently): drop it
    /// without closing, which could not reach the server, and get a new
    /// one.
    Unresponsive,
    /// The client certificate the session was opened with has expired: the
    /// session is closed, and no new one is opened until the certificate
    /// is replaced (ADR 0013, step 11).
    CertificateExpired,
}

/// The connection is down.
struct Down {
    /// When the next repeat gap is due.
    next_heartbeat: Instant,
}

struct Driver {
    device: Arc<OpcUaDevice>,
    edge: EdgeId,
    run: RunId,
    clock: Arc<dyn Clock>,
    out: mpsc::Sender<Result<SourceEvent, SourceError>>,
    /// Every configured channel.
    channels: Vec<ChannelId>,
    /// The channels gaps are recorded for: the monitored ones once a
    /// subscription exists; empty means every configured channel.
    gap_channels: Vec<ChannelId>,
    /// Receive time of each channel's last reading handed over.
    last_seen: HashMap<ChannelId, TimestampMs>,
    /// When `run` started: the start of a channel's first gap.
    started: TimestampMs,
    down: Option<Down>,
    trigger_on_reactivation: bool,
    watchdog: bool,
    certificate_alarm: CertificateAlarm,
    /// Values a session dropped as dead still delivered; discarded.
    late_values: Arc<AtomicU64>,
    /// Where each channel's data ended before this run.
    earlier: HashMap<ChannelId, TimestampMs>,
    /// History support per channel, read once per session (ADR 0015); feeds
    /// the backfill planner. `Unknown` until read.
    history: HistoryCapabilities,
    /// Shared with the backfill task, if any.
    hub: Option<Arc<BackfillHub>>,
    /// Nonblocking observability callback before closing a session.
    close_observer: Option<Arc<dyn Fn() + Send + Sync>>,
    link_observer: Option<Arc<dyn LinkObserver>>,
    /// The monitored nodes of the last subscribe, kept to publish again
    /// when a reactivated session (same subscription) is connected.
    backfill_tags: Vec<(ChannelId, opcua::types::NodeId)>,
}

type Shutdown = BoxFuture<'static, ()>;

impl Driver {
    /// The `Downtime` gap per channel with an earlier record, from that
    /// record to now. Later gaps then start at `started`, not before it.
    async fn downtime(&mut self) -> Result<(), Closed> {
        let mut earlier: Vec<(ChannelId, TimestampMs)> = std::mem::take(&mut self.earlier)
            .into_iter()
            .filter(|(id, last)| self.channels.contains(id) && *last < self.started)
            .collect();
        earlier.sort_by_key(|(id, _)| *id);
        for (channel, last_seen) in earlier {
            self.emit(SourceEvent::Gap(DataGap {
                channel,
                cause: GapCause::Downtime,
                last_seen,
                detected_at: self.started,
            }))
            .await?;
            self.last_seen.insert(channel, self.started);
        }
        Ok(())
    }

    async fn drive(
        mut self,
        mut session: Option<(ReadOnlySession, SessionEvents)>,
        mut shutdown: Shutdown,
    ) {
        if self.downtime().await.is_err() {
            return;
        }
        loop {
            let (current, events) = match session.take() {
                Some(s) => s,
                None => match self.establish(&mut shutdown).await {
                    Some(s) => s,
                    None => break,
                },
            };
            match self.serve(current, events, &mut shutdown).await {
                Served::Stop => break,
                Served::SessionEnded | Served::Unresponsive | Served::CertificateExpired => {
                    if let Some(observer) = &self.link_observer {
                        observer.link(LinkState::Down);
                    }
                }
            }
        }
        // Stopping while down: the gap runs until now. Stopping while
        // connected: from each channel's last value handed over, Kyubi
        // no longer reads it (ADR 0007, "Downtime gaps"; ADR 0013, shutdown
        // tail). Never a silent tail.
        let cause = match self.down.take() {
            Some(_) => GapCause::Disconnected,
            None => GapCause::Downtime,
        };
        let _ = self.gaps(cause).await;
        if let Some(observer) = &self.link_observer {
            observer.link(LinkState::Closed);
        }
    }

    /// Sets up a session, retrying with backoff and jitter while recording
    /// gaps. `None` on shutdown, when the consumer is gone, or after a
    /// failure the connector cannot go past.
    async fn establish(
        &mut self,
        shutdown: &mut Shutdown,
    ) -> Option<(ReadOnlySession, SessionEvents)> {
        let mut backoff = Backoff::new(&self.device.reconnect);
        let mut reported = false;
        loop {
            if let Some(observer) = &self.link_observer {
                observer.link(LinkState::Connecting);
            }
            let attempt = ReadOnlySession::connect(&self.device, &self.edge);
            let result = tokio::select! {
                biased;
                () = &mut *shutdown => return None,
                result = attempt => result,
            };
            if let Err(e) = &result {
                if let Some(observer) = &self.link_observer {
                    observer.link(LinkState::Down);
                }
                self.certificate_alarm.on(e);
            }
            match result {
                Ok(session) => return Some(session),
                Err(e) => match classify(&e) {
                    Failure::Fatal => {
                        tracing::error!(device = %self.device.id, error = %e, "cannot connect; the connector stops");
                        self.mark_down().await.ok()?;
                        let _ = self.out.send(Err(source_error(e))).await;
                        return None;
                    }
                    Failure::Report if !reported => {
                        reported = true;
                        tracing::error!(device = %self.device.id, error = %e, "cannot connect; retrying");
                        self.mark_down().await.ok()?;
                        self.out.send(Err(source_error(e))).await.ok()?;
                    }
                    Failure::Report | Failure::Transient => {
                        tracing::warn!(device = %self.device.id, error = %e, "cannot connect; retrying");
                        self.mark_down().await.ok()?;
                    }
                },
            }
            let retry_at = Instant::now() + backoff.next_delay();
            loop {
                let heartbeat = self.next_heartbeat();
                tokio::select! {
                    biased;
                    () = &mut *shutdown => return None,
                    () = tokio::time::sleep_until(retry_at) => break,
                    () = sleep_until(heartbeat) => self.heartbeat().await.ok()?,
                }
            }
        }
    }

    /// Runs one session until its events end, shutdown, or the consumer
    /// is gone.
    async fn serve(
        &mut self,
        session: ReadOnlySession,
        events: SessionEvents,
        shutdown: &mut Shutdown,
    ) -> Served {
        let (control_tx, mut control) = self.device.read_limits.control_channel();
        let (publish_tx, mut publish) = watch::channel(Instant::now());
        let (heard_tx, heard) = watch::channel(Instant::now());
        let mut poller = tokio::spawn(poll_events(
            events,
            control_tx,
            publish_tx,
            heard_tx,
            self.link_observer.clone(),
        ));
        let alive = Alive {
            heard,
            within: self.device.timeouts.dead_session,
        };
        let mut subscription: Option<DeviceSubscription> = None;
        let mut connected = false;
        // Consecutive windows without a publish response.
        let mut stalls = 0u32;
        // The watchdog counts from the later of the last publish response
        // and its own last action.
        let mut watched_since = Instant::now();
        let mut resubscribe_at: Option<Instant> = None;
        let mut publishing = true;
        let certificate = session.client_certificate().cloned();
        // Checked at once, for the warning; then at expiry.
        let mut certificate_check_at = certificate.as_ref().map(|_| Instant::now());

        let served = loop {
            let window = self.stall_window(
                subscription
                    .as_ref()
                    .map(DeviceSubscription::revised_settings),
            );
            let stall_at = (self.watchdog && connected && subscription.is_some())
                .then(|| (*publish.borrow()).max(watched_since) + window);
            let heartbeat = self.next_heartbeat();
            let dead_at = connected.then(|| alive.dead_at());
            let step = tokio::select! {
                biased;
                () = &mut *shutdown => Err(Served::Stop),
                // Before anything else: a dead session is not asked for
                // anything more.
                () = sleep_until(dead_at) => {
                    if alive.is_dead() {
                        tracing::warn!(
                            device = %self.device.id,
                            after = ?alive.within,
                            "nothing heard from the session; dropping it"
                        );
                        Err(Served::Unresponsive)
                    } else {
                        // Heard from since; the next turn waits again.
                        Ok(())
                    }
                }
                // Before any reading is taken: a continuous stream must not
                // starve the expiry check.
                () = sleep_until(certificate_check_at) => match &certificate {
                    Some(c) => {
                        certificate_check_at = Some(self.next_certificate_check(c));
                        self.check_certificate(c)
                    }
                    None => Ok(()),
                },
                change = control.recv() => match change {
                    Some(Change::Connected(new_session)) => {
                        connected = true;
                        if new_session {
                            self.history.clear();
                        }
                        stalls = 0;
                        watched_since = Instant::now();
                        match self.mark_up().await {
                            Err(Closed) => Err(Served::Stop),
                            Ok(()) if new_session || subscription.is_none() => after_resubscribe(
                                self.resubscribe(&session, &mut subscription, &mut resubscribe_at, &alive)
                                    .await,
                            ),
                            Ok(()) => {
                                // Finding 4: a reactivated session does not
                                // publish again until triggered.
                                if self.trigger_on_reactivation {
                                    session.trigger_publish_now();
                                }
                                // The subscription and what was detected
                                // still hold: backfill can read again.
                                self.publish_backfill(&session);
                                Ok(())
                            }
                        }
                    }
                    Some(Change::Lost) => {
                        connected = false;
                        self.withdraw_backfill();
                        // Readings received before the loss come first.
                        match self.hand_over(&mut subscription).await {
                            Ok(()) => self.mark_down().await.map_err(|Closed| Served::Stop),
                            Err(Closed) => Err(Served::Stop),
                        }
                    }
                    None => Err(Served::SessionEnded),
                },
                event = next_event(&mut subscription) => match event {
                    Some(event) => self.emit(event).await.map_err(|Closed| Served::Stop),
                    // The subscription's queue closed: the server ended it.
                    // Replace it now (deleting it lets the library forget
                    // it); without a connection, the next one creates it.
                    None if connected => {
                        watched_since = Instant::now();
                        after_resubscribe(
                            self.resubscribe(&session, &mut subscription, &mut resubscribe_at, &alive)
                                .await,
                        )
                    }
                    None => {
                        subscription = None;
                        Ok(())
                    }
                },
                changed = publish.changed(), if publishing => {
                    // An error means the poller is gone; its end arrives
                    // on `control`.
                    publishing = changed.is_ok();
                    stalls = 0;
                    Ok(())
                }
                () = sleep_until(stall_at) => {
                    stalls = stalls.saturating_add(1);
                    watched_since = Instant::now();
                    tracing::warn!(
                        device = %self.device.id,
                        window = ?window,
                        stalls,
                        "no publish response for a whole window; recorded as Silence gaps"
                    );
                    let recorded = match self.hand_over(&mut subscription).await {
                        Ok(()) => self.gaps(GapCause::Silence).await,
                        Err(Closed) => Err(Closed),
                    };
                    match recorded {
                        Err(Closed) => Err(Served::Stop),
                        Ok(()) if stalls < self.device.read_limits.stall_windows_before_resubscribe.get() => {
                            session.trigger_publish_now();
                            Ok(())
                        }
                        Ok(()) => {
                            // The configured recovery windows elapsed: the subscription is
                            // stuck, or the connection is dead.
                            stalls = 0;
                            let result = self
                                .resubscribe(&session, &mut subscription, &mut resubscribe_at, &alive)
                                .await;
                            watched_since = Instant::now();
                            after_resubscribe(result)
                        }
                    }
                }
                () = sleep_until(resubscribe_at), if connected => {
                    watched_since = Instant::now();
                    after_resubscribe(
                        self.resubscribe(&session, &mut subscription, &mut resubscribe_at, &alive)
                            .await,
                    )
                }
                () = sleep_until(heartbeat) => self.heartbeat().await.map_err(|Closed| Served::Stop),
            };
            if let Err(served) = step {
                break served;
            }
        };

        self.withdraw_backfill();
        // Close the session; hand over what was received, before and while
        // closing.
        let _ = self.hand_over(&mut subscription).await;
        if let Served::Unresponsive = served {
            // Nothing more is asked of it. What it still delivers is
            // counted, on the side, then its event loop is stopped, which
            // drops the dead connection.
            let dropped = Dropped {
                session,
                poller,
                subscription: subscription.take(),
                control,
                at: self.clock.wall(),
            };
            tokio::spawn(drain(
                dropped,
                self.device.timeouts.close,
                self.late_values.clone(),
                self.device.id.clone(),
            ));
            let _ = self.mark_down().await;
            return served;
        }
        if let Some(observer) = &self.close_observer {
            observer();
        }
        let close_deadline = Instant::now() + self.device.timeouts.session_close;
        let closed = session.close().await;
        let _ = self.hand_over(&mut subscription).await;
        match closed {
            // Closed: the events end on their own.
            Ok(()) => {
                if tokio::time::timeout_at(close_deadline, &mut poller)
                    .await
                    .is_err()
                {
                    tracing::warn!(device = %self.device.id, "the session's events did not end after closing");
                    poller.abort();
                    let _ = (&mut poller).await;
                }
            }
            // Not closed (down, or too slow): waiting longer would not
            // help.
            Err(e) => {
                tracing::warn!(device = %self.device.id, error = %e, "closing the session failed");
                poller.abort();
                let _ = (&mut poller).await;
            }
        }
        // The events have ended: nothing more can arrive. Everything that
        // did is handed over, so the closing gap comes after it.
        let _ = self.hand_over(&mut subscription).await;
        if let Served::SessionEnded | Served::CertificateExpired = served {
            // The gaps go on in `establish` (nothing new if already down).
            let _ = self.mark_down().await;
        }
        served
    }

    /// When the session's client certificate `cert` is next checked: at
    /// its expiry, or within the captured check interval if that is sooner, so a
    /// jump of the wall clock is seen.
    fn next_certificate_check(&self, cert: &ClientCertificate) -> Instant {
        let left_ms = cert.not_after.get().saturating_sub(self.clock.wall().get());
        let left = Duration::from_millis(u64::try_from(left_ms).unwrap_or(0));
        Instant::now() + left.min(self.device.read_limits.certificate_check_interval())
    }

    /// Checks the session's client certificate `cert` against the wall
    /// clock: `ClientCertificateExpiring` within the captured warning horizon of its
    /// expiry; once expired, `ClientCertificateExpired` and the session
    /// ends.
    fn check_certificate(&self, cert: &ClientCertificate) -> Result<(), Served> {
        let now = self.clock.wall();
        if cert.expires_within(now, Duration::ZERO) {
            tracing::error!(
                device = %self.device.id,
                cert = %cert.cert.display(),
                not_after = %cert.not_after_text,
                "the client certificate has expired; closing the session until it is replaced"
            );
            self.certificate_alarm
                .client_expired(&cert.cert, &cert.not_after_text);
            return Err(Served::CertificateExpired);
        }
        if cert.expires_within(now, self.device.read_limits.certificate_warning()) {
            self.certificate_alarm.client_expiring(cert);
        }
        Ok(())
    }

    /// Hands over every event the subscription has already received, so
    /// that a gap recorded next comes after them.
    async fn hand_over(
        &mut self,
        subscription: &mut Option<DeviceSubscription>,
    ) -> Result<(), Closed> {
        if let Some(s) = subscription {
            for event in s.ready() {
                self.emit(event).await?;
            }
        }
        Ok(())
    }

    /// Replaces the subscription: deletes the old one, if any, and creates
    /// a new one. If the server refuses, it is tried again after the
    /// initial reconnect delay; if the session does not answer at all, the
    /// caller replaces the session. Neither step waits past the session
    /// going dead.
    async fn resubscribe(
        &mut self,
        session: &ReadOnlySession,
        subscription: &mut Option<DeviceSubscription>,
        retry_at: &mut Option<Instant>,
        alive: &Alive,
    ) -> Result<Answer, Closed> {
        *retry_at = None;
        if let Some(old) = subscription.take()
            && let Answer::Unanswered = self.retire(session, old, alive).await?
        {
            tracing::warn!(device = %self.device.id, "the session went dead while deleting the old subscription; replacing it");
            return Ok(Answer::Unanswered);
        }
        Ok(match self.subscribe(session, alive).await {
            Ok(s) => {
                *subscription = Some(s);
                Answer::Answered
            }
            Err(Answer::Answered) => {
                *retry_at = Some(Instant::now() + self.device.reconnect.initial);
                Answer::Answered
            }
            Err(Answer::Unanswered) => {
                tracing::warn!(device = %self.device.id, "the session does not answer; replacing it");
                Answer::Unanswered
            }
        })
    }

    /// Deletes a subscription that is replaced and hands over what it still
    /// holds. Bounded by `timeouts.close`, and by the session going dead
    /// (`Unanswered`).
    async fn retire(
        &mut self,
        session: &ReadOnlySession,
        mut old: DeviceSubscription,
        alive: &Alive,
    ) -> Result<Answer, Closed> {
        let answer = tokio::select! {
            deleted = tokio::time::timeout(self.device.timeouts.close, old.delete(session)) => {
                match deleted {
                    Ok(Ok(())) => {}
                    // On a new session the server no longer knows it; the
                    // library forgets it all the same.
                    Ok(Err(e)) => tracing::debug!(error = %e, "deleting the old subscription"),
                    Err(_) => tracing::warn!("deleting the old subscription took too long"),
                }
                Answer::Answered
            }
            () = alive.dead() => Answer::Unanswered,
        };
        for event in old.ready() {
            self.emit(event).await?;
        }
        Ok(answer)
    }

    /// Creates the subscription, resolving channels by namespace URI.
    /// Bounded by `timeouts.connect` and by the session going dead; the
    /// error says whether the session answered.
    async fn subscribe(
        &mut self,
        session: &ReadOnlySession,
        alive: &Alive,
    ) -> Result<DeviceSubscription, Answer> {
        let created = tokio::select! {
            created = tokio::time::timeout(
                self.device.timeouts.connect,
                DeviceSubscription::create(
                    session,
                    &self.device,
                    self.run,
                    self.clock.clone(),
                    &self.last_seen,
                ),
            ) => created.ok(),
            () = alive.dead() => None,
        };
        match created {
            Some(Ok(subscription)) => {
                self.gap_channels = subscription.monitored().collect();
                self.detect_history(session, alive).await;
                Ok(subscription)
            }
            Some(Err(e)) => {
                tracing::warn!(device = %self.device.id, error = %e, "cannot create the subscription; retrying");
                Err(Answer::Answered)
            }
            None => {
                tracing::warn!(device = %self.device.id, "creating the subscription got no answer in time");
                Err(Answer::Unanswered)
            }
        }
    }

    /// Reads `AccessLevel` and `Historizing` of the monitored channels not
    /// read yet on this session (ADR 0015). Best effort, bounded by
    /// `timeouts.connect` and by the session going dead: a failure leaves
    /// the channels `Unknown`, so the planner defers rather than guesses.
    async fn detect_history(&mut self, session: &ReadOnlySession, alive: &Alive) {
        let detected = tokio::select! {
            detected = tokio::time::timeout(self.device.timeouts.connect, async {
                let namespaces = session.namespaces().await?;
                let tags: Vec<(ChannelId, opcua::types::NodeId)> = self
                    .device
                    .channels
                    .iter()
                    .filter_map(|c| {
                        let id = c.source_channel(&self.device.id).id();
                        let node = namespaces.node_id(&c.node).ok()?;
                        self.gap_channels.contains(&id).then_some((id, node))
                    })
                    .collect();
                self.history.detect_with_limit(session, &tags, self.device.read_limits.history_tags_per_read).await.map(|()| tags)
            }) => detected.ok(),
            () = alive.dead() => None,
        };
        match detected {
            Some(Ok(tags)) => {
                self.backfill_tags = tags;
                self.publish_backfill(session);
                let (mut supported, mut unsupported, mut unknown) = (0_usize, 0_usize, 0_usize);
                for id in &self.gap_channels {
                    match self.history.get(id) {
                        HistorySupport::Supported => supported += 1,
                        HistorySupport::Unsupported => unsupported += 1,
                        HistorySupport::Unknown => unknown += 1,
                    }
                }
                tracing::info!(
                    device = %self.device.id,
                    supported,
                    unsupported,
                    unknown,
                    "history support detected"
                );
            }
            Some(Err(e)) => {
                tracing::warn!(device = %self.device.id, error = %e, "cannot detect history support; channels stay unknown");
            }
            None => {
                tracing::warn!(device = %self.device.id, "detecting history support got no answer in time; channels stay unknown");
            }
        }
    }

    /// Hands the backfill task this session, the monitored nodes and what
    /// history support was detected for them.
    fn publish_backfill(&self, session: &ReadOnlySession) {
        let Some(hub) = &self.hub else { return };
        let tags = &self.backfill_tags;
        if tags.is_empty() {
            return;
        }
        let channels: Vec<BackfillChannel> = self
            .device
            .channels
            .iter()
            .filter_map(|c| {
                let channel = c.source_channel(&self.device.id);
                let (_, node) = tags.iter().find(|(id, _)| *id == channel.id())?;
                Some(BackfillChannel {
                    channel,
                    node: node.clone(),
                })
            })
            .collect();
        let support = tags
            .iter()
            .map(|(id, _)| (*id, self.history.get(id)))
            .collect();
        hub.publish(
            session.history_handle(),
            session.encoding_context(),
            channels,
            support,
        );
    }

    /// The connection is lost or the session replaced: backfill reads fail
    /// at once instead of waiting for a dead session.
    fn withdraw_backfill(&self) {
        if let Some(hub) = &self.hub {
            hub.withdraw();
        }
    }

    /// Records the loss of the connection: a gap per channel, then one
    /// every `gap_heartbeat`. Nothing if already down.
    async fn mark_down(&mut self) -> Result<(), Closed> {
        if self.down.is_some() {
            return Ok(());
        }
        self.down = Some(Down {
            next_heartbeat: Instant::now() + self.device.gap_heartbeat,
        });
        self.gaps(GapCause::Disconnected).await
    }

    /// Records the reconnection: the closing gap per channel. Nothing if
    /// not down.
    async fn mark_up(&mut self) -> Result<(), Closed> {
        if self.down.take().is_none() {
            return Ok(());
        }
        self.gaps(GapCause::Disconnected).await
    }

    async fn heartbeat(&mut self) -> Result<(), Closed> {
        if let Some(down) = self.down.as_mut() {
            down.next_heartbeat += self.device.gap_heartbeat;
        }
        self.gaps(GapCause::Disconnected).await
    }

    fn next_heartbeat(&self) -> Option<Instant> {
        self.down.as_ref().map(|d| d.next_heartbeat)
    }

    /// A gap of `cause` for each gap channel, from its last reading to now.
    async fn gaps(&mut self, cause: GapCause) -> Result<(), Closed> {
        let now = self.clock.wall();
        let channels = if self.gap_channels.is_empty() {
            self.channels.clone()
        } else {
            self.gap_channels.clone()
        };
        for channel in channels {
            let last_seen = self
                .last_seen
                .get(&channel)
                .copied()
                .unwrap_or(self.started);
            self.emit(SourceEvent::Gap(DataGap {
                channel,
                cause,
                last_seen,
                detected_at: now,
            }))
            .await?;
        }
        Ok(())
    }

    async fn emit(&mut self, event: SourceEvent) -> Result<(), Closed> {
        if let SourceEvent::Reading(reading) = &event {
            self.last_seen.insert(reading.channel.id(), reading.t_wall);
        }
        self.out.send(Ok(event)).await.map_err(|_| Closed)
    }

    /// No publish response for this long while connected is a stall: the
    /// server sends at least a keep-alive every accepted keepalive count of
    /// publishing intervals. Never shorter than `timeouts.dead_session`: a
    /// slow server or network delays every response, so a shorter window
    /// would record Silence for values that are only late, and replace a
    /// subscription that is merely slow (ADR 0013, step 6).
    fn stall_window(&self, revised: Option<super::SubscriptionSettings>) -> Duration {
        self.device.read_limits.stall_window(
            self.device.publishing_interval,
            self.device.timeouts.dead_session,
            revised.map(|value| (value.publishing_interval, value.max_keep_alive_count)),
        )
    }
}

/// When a connected session was last heard from, and how long it may be
/// silent before it is dead (ADR 0013).
struct Alive {
    heard: watch::Receiver<Instant>,
    within: Duration,
}

impl Alive {
    /// When the session is dead unless heard from before.
    fn dead_at(&self) -> Instant {
        *self.heard.borrow() + self.within
    }

    fn is_dead(&self) -> bool {
        Instant::now() >= self.dead_at()
    }

    /// Completes once nothing has been heard for `within`.
    async fn dead(&self) {
        while !self.is_dead() {
            tokio::time::sleep_until(self.dead_at()).await;
        }
    }
}

/// The next event of the subscription, if there is one; never completes
/// without one.
async fn next_event(subscription: &mut Option<DeviceSubscription>) -> Option<SourceEvent> {
    match subscription {
        Some(s) => s.next().await,
        None => std::future::pending().await,
    }
}

/// Completes at `at`, or never.
async fn sleep_until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use kyubi_core::Severity;
    use opcua::types::StatusCode;

    use super::*;

    /// The driver runs on a spawned task, so every session future it awaits
    /// must be `Send`. This fails to compile if one is not: with the
    /// library's `StreamConnector` used directly, `ReadOnlySession::connect`
    /// was not (see `transport::connector`).
    #[expect(dead_code, reason = "checked by the compiler, never called")]
    fn session_futures_are_send(device: &OpcUaDevice, edge: &EdgeId, session: &ReadOnlySession) {
        fn send<T: Send>(_: T) {}
        send(ReadOnlySession::connect(device, edge));
        send(session.namespaces());
        send(browse(
            session,
            &device.browse,
            device.read_limits.browse_options(),
        ));
        send(session.close());
    }

    #[test]
    fn our_configuration_problems_stop_the_connector() {
        let fatal = SessionError::MissingClientCertificate {
            cert: PathBuf::from("/pki/own/cert.der"),
            key: PathBuf::from("/pki/private/private.pem"),
        };
        assert_eq!(classify(&fatal), Failure::Fatal);
        let invalid_policy = SessionError::Service {
            service: "read policy",
            source: opcua::types::Error::new(
                StatusCode::BadConfigurationError,
                "invalid captured policy",
            ),
        };
        assert_eq!(classify(&invalid_policy), Failure::Fatal);
        let password = SessionError::PasswordFile {
            path: PathBuf::from("/run/secrets/pw"),
            source: std::io::Error::other("gone"),
        };
        assert_eq!(classify(&password), Failure::Fatal);
    }

    #[test]
    fn the_network_and_the_server_are_retried() {
        let unreachable = SessionError::Service {
            service: "GetEndpoints",
            source: opcua::types::Error::new(StatusCode::BadCommunicationError, "refused"),
        };
        assert_eq!(classify(&unreachable), Failure::Transient);
        let slow = SessionError::TimedOut {
            step: "GetEndpoints",
            after: Duration::from_secs(30),
        };
        assert_eq!(classify(&slow), Failure::Transient);
        let no_endpoint = SessionError::NoMatchingEndpoint {
            url: "opc.tcp://plc:4840".into(),
            wanted: "SignAndEncrypt".into(),
            offered: vec![],
        };
        assert_eq!(classify(&no_endpoint), Failure::Report);
        // Replaced by an operator: picked up without a restart.
        let expired = SessionError::ClientCertificateExpired {
            cert: PathBuf::from("/pki/own/cert.der"),
            not_after: "2026-10-30T20:00:00+00:00".into(),
        };
        assert_eq!(classify(&expired), Failure::Report);
    }

    #[test]
    fn an_expired_client_certificate_is_reported_with_its_own_type() {
        let expired = SessionError::ClientCertificateExpired {
            cert: PathBuf::from("/pki/own/cert.der"),
            not_after: "2026-10-30T20:00:00+00:00".into(),
        };
        let reported = source_error(expired);
        assert!(matches!(reported, SourceError::ClientCertificateExpired(_)));
        assert!(reported.to_string().contains("expired"));
        let other = SessionError::TimedOut {
            step: "GetEndpoints",
            after: Duration::from_secs(30),
        };
        assert!(matches!(source_error(other), SourceError::Connect(_)));
    }

    #[tokio::test(start_paused = true)]
    async fn captured_certificate_policy_reaches_timer_and_alarms() {
        let sink = kyubi_core::testing::RecordingAlarms::new();
        struct FixedClock;
        impl Clock for FixedClock {
            fn wall(&self) -> TimestampMs {
                TimestampMs::new(0)
            }
            fn mono(&self) -> kyubi_core::MonoNs {
                kyubi_core::MonoNs::new(0)
            }
        }
        let clock = Arc::new(FixedClock);
        let policy: super::super::ReadLimits =
            toml::from_str("certificate_check_interval_ms = 200\ncertificate_warning_days = 7")
                .unwrap();
        let device = OpcUaDevice::builder("cert-policy", "opc.tcp://localhost:4840")
            .read_limits(policy)
            .build()
            .unwrap();
        let source = OpcUaSource::new(
            device,
            EdgeId::new("cert-fixture").unwrap(),
            RunId::new(1),
            clock.clone(),
            Arc::new(sink.clone()),
        );
        let (out, _events) = source.device.read_limits.output_channel();
        let started = source.clock.wall();
        let driver = Driver {
            device: source.device.clone(),
            edge: source.edge.clone(),
            run: source.run,
            clock: source.clock.clone(),
            out,
            channels: source
                .device
                .channels
                .iter()
                .map(|c| c.source_channel(&source.device.id).id())
                .collect(),
            gap_channels: Vec::new(),
            last_seen: HashMap::new(),
            started,
            down: None,
            trigger_on_reactivation: source.trigger_on_reactivation,
            watchdog: source.watchdog,
            certificate_alarm: source.certificate_alarm.clone(),
            late_values: source.late_values.clone(),
            earlier: source.earlier.clone(),
            history: HistoryCapabilities::default(),
            hub: source.hub.clone(),
            close_observer: source.close_observer.clone(),
            link_observer: source.link_observer.clone(),
            backfill_tags: Vec::new(),
        };
        let cert = |remaining_ms: i64| ClientCertificate {
            cert: PathBuf::from("/fixture/cert.der"),
            key: PathBuf::from("/fixture/private.pem"),
            thumbprint: "AB".into(),
            not_after: TimestampMs::new(clock.wall().get() + remaining_ms),
            not_after_text: remaining_ms.to_string(),
        };
        let distant = cert(8 * 86400 * 1000);
        assert!(driver.check_certificate(&distant).is_ok());
        assert!(sink.alarms().is_empty());
        let now = Instant::now();
        assert_eq!(
            driver.next_certificate_check(&distant) - now,
            Duration::from_millis(200)
        );
        assert_eq!(
            driver.next_certificate_check(&cert(50)) - now,
            Duration::from_millis(50)
        );
        assert!(driver.check_certificate(&cert(6 * 86400 * 1000)).is_ok());
        assert!(matches!(
            sink.alarms()[0].kind,
            AlarmKind::ClientCertificateExpiring { .. }
        ));
        assert!(matches!(
            driver.check_certificate(&cert(-1)),
            Err(Served::CertificateExpired)
        ));
        assert!(matches!(
            sink.alarms()[1].kind,
            AlarmKind::ClientCertificateExpired { .. }
        ));
    }

    #[test]
    fn client_certificate_alarms_are_raised_once_per_certificate() {
        let sink = kyubi_core::testing::RecordingAlarms::new();
        let edge = EdgeId::new("edge-1").unwrap();
        let alarm = CertificateAlarm {
            sink: Arc::new(sink.clone()),
            site: AlarmSite::Device {
                log: LogId::raw(edge),
                device: DeviceId::new("plc-1").unwrap(),
            },
            clock: Arc::new(crate::SystemClock::new()),
            raised: Arc::new(AtomicBool::new(false)),
            client: Arc::default(),
        };
        let cert = |not_after: &str| ClientCertificate {
            cert: PathBuf::from("/pki/own/cert.der"),
            key: PathBuf::from("/pki/private/private.pem"),
            thumbprint: "AB".into(),
            not_after: TimestampMs::new(0),
            not_after_text: not_after.into(),
        };
        let (old, new) = (
            cert("2026-10-30T20:00:00+00:00"),
            cert("2028-10-30T20:00:00+00:00"),
        );
        alarm.client_expiring(&old);
        alarm.client_expiring(&old);
        // At expiry, by the running check and by each refused connect.
        alarm.client_expired(&old.cert, &old.not_after_text);
        alarm.on(&SessionError::ClientCertificateExpired {
            cert: old.cert.clone(),
            not_after: old.not_after_text.clone(),
        });
        // A replacement is a new certificate.
        alarm.client_expiring(&new);
        let raised: Vec<_> = sink
            .alarms()
            .into_iter()
            .map(|a| (a.severity(), a.kind))
            .collect();
        assert!(
            matches!(
                raised.as_slice(),
                [
                    (Severity::Warning, AlarmKind::ClientCertificateExpiring { not_after: a, .. }),
                    (Severity::Critical, AlarmKind::ClientCertificateExpired { not_after: b, .. }),
                    (Severity::Warning, AlarmKind::ClientCertificateExpiring { not_after: c, .. }),
                ] if *a == old.not_after_text && *b == old.not_after_text && *c == new.not_after_text
            ),
            "{raised:?}"
        );
    }
}
