//! Kokonoe's publisher: the first [`Sink`] (ADR 0011, ADR 0018; M6 step 4).
//!
//! Reads sealed records through [`LogReplay`] after the persisted position,
//! publishes them at QoS 1 in `seq` order, and advances the position only
//! over the contiguous prefix the broker has acknowledged. It never writes
//! the log, so a broker that is down stalls only this task, never ingest.
//! After a crash it resumes from the persisted position and republishes
//! what was not yet persisted: duplicates, never gaps; subscribers drop them
//! by `seq`.
//!
//! Step 5: the compacted view ([`CompactedView`], rebuilt from the log on
//! first use) decides `retain`: only a record that becomes the latest under
//! `replaces_latest` and is new to the view is retained; a redelivery or a
//! replay from an older position never is. **Birth** republishes the view
//! retained, then `_status` online, on restart and whenever the broker
//! reports a new session (`session_present` false), not on a reconnect
//! that kept the session.
//!
//! Step 6: [`KokonoeProjection`] is the encoder (topic map + JSON payload).
//! A gap becomes the retained latest; a backfilled value is published but
//! retained only forward in source time; a `GapRecovery` goes to the
//! signal's `_recovery`, never retained.

use std::collections::{HashMap, HashSet};
use std::future::poll_fn;
use std::pin::Pin;
use std::time::Duration;

use crate::{
    CompactedView, KokonoeProjection, KokonoeTransport, Projected, Projection, PublishToken,
    status_json,
};
use async_trait::async_trait;
use futures_core::Stream;
use kyubi_adapter_contract::{AckTracker, KokonoePosition};
use kyubi_core::{
    BoxFuture, Envelope, LogId, LogReplay, LogStoreError, Record, SeqId, Sink, SinkError,
};
use kyubi_payload::{Latest, MessageKind};
use tokio::time::{Instant, sleep, timeout};

use crate::position::{PositionFile, PositionLoad};

/// One message to publish for a record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutgoingMessage {
    /// The MQTT topic.
    pub topic: String,
    /// The payload bytes.
    pub payload: Vec<u8>,
    /// Whether the broker may retain it (config). The publisher retains it
    /// only if the compacted view also says so (it becomes the latest and
    /// is not a redelivery or replay).
    pub retain: bool,
}

/// Turns a sealed record into its message, or `None` if it is not
/// published (it then counts as delivered at once).
#[async_trait]
pub trait KokonoeEncoder: Send {
    /// Status message under the same output layout as the data encoder.
    fn status_payload(&self, online: bool) -> Vec<u8> {
        status_json(online).into_bytes()
    }

    /// The message for `envelope`, if any.
    fn encode(&mut self, envelope: &Envelope) -> Option<OutgoingMessage>;

    /// Encode with access to sealed history. A read error leaves delivery
    /// pending so a transient WAL failure cannot discard a recovery.
    async fn encode_from_log(
        &mut self,
        envelope: &Envelope,
        _log: &mut dyn LogReplay,
        _retained_only: bool,
    ) -> Result<Option<OutgoingMessage>, LogStoreError> {
        Ok(self.encode(envelope))
    }

    /// Records up to `through` are acknowledged and persisted; an encoder
    /// may forget state it kept only for them.
    fn delivered(&mut self, _through: SeqId) {}

    /// How many gaps the encoder still remembers (0 if it keeps none).
    fn gap_entries(&self) -> usize {
        0
    }
}

impl<F> KokonoeEncoder for F
where
    F: FnMut(&Envelope) -> Option<OutgoingMessage> + Send,
{
    fn encode(&mut self, envelope: &Envelope) -> Option<OutgoingMessage> {
        self(envelope)
    }
}

/// Step 6: the topic map and the JSON payload. A `state` message may be
/// retained (the view decides); a `_recovery` message never is. A recovery
/// whose gap is unknown is logged and not published.
#[async_trait]
impl KokonoeEncoder for KokonoeProjection {
    fn status_payload(&self, online: bool) -> Vec<u8> {
        crate::payload::status_json_with_layout(online, self.map().tree().layout()).into_bytes()
    }

    fn encode(&mut self, envelope: &Envelope) -> Option<OutgoingMessage> {
        outgoing(envelope, self.project(envelope))
    }

    async fn encode_from_log(
        &mut self,
        envelope: &Envelope,
        log: &mut dyn LogReplay,
        retained_only: bool,
    ) -> Result<Option<OutgoingMessage>, LogStoreError> {
        let mut channel = None;
        if let Some(Ok(recovery)) = envelope.open::<kyubi_history_contract::GapRecovery>() {
            if retained_only {
                return Ok(None);
            }
            let gap = &recovery.gap;
            if &gap.log == log.log() && gap.seq < envelope.id() {
                channel = read_batch(log, gap.seq, 1)
                    .await?
                    .first()
                    .and_then(|entry| match entry.record() {
                        Record::DataGap(data) if entry.id() == gap.seq => Some(data.channel),
                        _ => None,
                    });
            }
        }
        Ok(outgoing(envelope, self.project_resolved(envelope, channel)))
    }

    fn delivered(&mut self, through: SeqId) {
        KokonoeProjection::delivered(self, through);
    }

    fn gap_entries(&self) -> usize {
        self.known_gaps()
    }
}

fn outgoing(envelope: &Envelope, projection: Projection) -> Option<OutgoingMessage> {
    match projection {
        Projection::Publish(Projected { topic, message }) => Some(OutgoingMessage {
            topic: topic.as_str().to_owned(),
            retain: message.kind() == MessageKind::State,
            payload: message.into_bytes(),
        }),
        Projection::NotPublished => None,
        Projection::UnknownGap(gap) => {
            tracing::warn!(seq = envelope.id().get(), gap = %gap, "kokonoe: recovery of an unknown gap; not published");
            None
        }
    }
}

/// Publisher tuning. Checked by [`PublisherConfig::validate`].
#[derive(Debug, Clone, Copy)]
pub struct PublisherConfig {
    /// Most publishes awaiting `PUBACK` at once, 1 to [`MAX_WINDOW`]
    /// (default 32).
    pub window: usize,
    /// How long to wait for new records or acknowledgements per loop,
    /// above zero and at most `ack_timeout` (default 200 ms).
    pub poll: Duration,
    /// With publishes in flight and no acknowledgement for this long, the
    /// publisher forgets them and republishes from the position (a lost
    /// session drops them on the broker side). [`MIN_ACK_TIMEOUT`] to
    /// [`MAX_ACK_TIMEOUT`] (default 10 s).
    pub ack_timeout: Duration,
}

/// Largest in-flight window: `rumqttc`'s default in-flight limit, so the
/// whole window is on the wire rather than queued in the client.
pub const MAX_WINDOW: usize = crate::DEFAULT_SETTINGS.max_window as usize;
/// Shortest ack timeout.
pub const MIN_ACK_TIMEOUT: Duration =
    Duration::from_millis(crate::DEFAULT_SETTINGS.min_ack_timeout_ms);
/// Longest ack timeout.
pub const MAX_ACK_TIMEOUT: Duration =
    Duration::from_millis(crate::DEFAULT_SETTINGS.max_ack_timeout_ms);

/// A [`PublisherConfig`] value out of range.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PublisherConfigError {
    /// `window` is 0 or above [`MAX_WINDOW`].
    #[error("window must be 1..={MAX_WINDOW}, got {0}")]
    Window(usize),
    /// `ack_timeout` is outside [`MIN_ACK_TIMEOUT`]..=[`MAX_ACK_TIMEOUT`].
    #[error("ack_timeout must be 10 ms..=600 s, got {0:?}")]
    AckTimeout(Duration),
    /// `poll` is zero or longer than `ack_timeout`.
    #[error("poll must be above zero and at most ack_timeout, got {0:?}")]
    Poll(Duration),
    /// Captured operating admission failed.
    #[error("{0}")]
    Policy(String),
}

impl PublisherConfig {
    /// Validate against the exact captured adapter admission, not library defaults.
    pub fn validate_with_settings(
        &self,
        settings: crate::MqttSettings,
    ) -> Result<(), PublisherConfigError> {
        settings.validate().map_err(PublisherConfigError::Policy)?;
        if u64::try_from(self.window).map_err(|_| PublisherConfigError::Window(self.window))?
            > settings.max_window
            || u64::try_from(self.window).map_err(|_| PublisherConfigError::Window(self.window))?
                > settings.inflight_limit
            || u64::try_from(self.window).map_err(|_| PublisherConfigError::Window(self.window))?
                > settings.ack_capacity
            || self.window == 0
        {
            return Err(PublisherConfigError::Window(self.window));
        }
        if !(Duration::from_millis(settings.min_ack_timeout_ms)
            ..=Duration::from_millis(settings.max_ack_timeout_ms))
            .contains(&self.ack_timeout)
        {
            return Err(PublisherConfigError::AckTimeout(self.ack_timeout));
        }
        if self.poll.is_zero() || self.poll > self.ack_timeout {
            return Err(PublisherConfigError::Poll(self.poll));
        }
        Ok(())
    }
    /// Checks every value is in range.
    pub fn validate(&self) -> Result<(), PublisherConfigError> {
        if !(1..=MAX_WINDOW).contains(&self.window) {
            return Err(PublisherConfigError::Window(self.window));
        }
        if !(MIN_ACK_TIMEOUT..=MAX_ACK_TIMEOUT).contains(&self.ack_timeout) {
            return Err(PublisherConfigError::AckTimeout(self.ack_timeout));
        }
        if self.poll.is_zero() || self.poll > self.ack_timeout {
            return Err(PublisherConfigError::Poll(self.poll));
        }
        Ok(())
    }
}

impl Default for PublisherConfig {
    fn default() -> Self {
        Self {
            window: crate::DEFAULT_SETTINGS.window as usize,
            poll: Duration::from_millis(crate::DEFAULT_SETTINGS.poll_ms),
            ack_timeout: Duration::from_millis(crate::DEFAULT_SETTINGS.ack_timeout_ms),
        }
    }
}

/// Kokonoe's publisher over a [`KokonoeTransport`].
pub struct KokonoePublisher<T, E> {
    transport: T,
    encoder: E,
    file: PositionFile,
    log: LogId,
    config: PublisherConfig,
    idle_ack: Duration,
    birth_ack_allowance: usize,
    /// Publishes awaiting `PUBACK` at once now: the host's window, never above `config.window`.
    active: usize,
    view_rebuild_records: usize,
    tracker: AckTracker,
    tokens: HashMap<PublishToken, SeqId>,
    persisted: Option<SeqId>,
    last_progress: Instant,
    resumed: PositionLoad,
    view: CompactedView,
    view_built: bool,
    birth_pending: bool,
    status: Option<String>,
    context_messages: Vec<(String, Vec<u8>)>,
}

impl<T: KokonoeTransport, E: KokonoeEncoder> KokonoePublisher<T, E> {
    /// The encoder, to respell its payloads from a signed contract's lines.
    pub fn encoder_mut(&mut self) -> &mut E {
        &mut self.encoder
    }
    /// A publisher for `log`, resuming from `file` (a missing or untrusted
    /// file resumes from the first record and says so). Fails if `config`
    /// is out of range.
    pub fn open(
        transport: T,
        encoder: E,
        file: PositionFile,
        log: LogId,
        config: PublisherConfig,
    ) -> Result<Self, PublisherConfigError> {
        Self::open_with_settings(
            transport,
            encoder,
            file,
            log,
            config,
            crate::MqttSettings::default(),
        )
    }
    /// Capture the adapter's declared admission while preserving legacy open callers.
    pub fn open_with_settings(
        transport: T,
        encoder: E,
        file: PositionFile,
        log: LogId,
        config: PublisherConfig,
        settings: crate::MqttSettings,
    ) -> Result<Self, PublisherConfigError> {
        config.validate_with_settings(settings)?;
        let resumed = file.load(&log);
        let position = resumed.position();
        Ok(Self {
            transport,
            encoder,
            file,
            log,
            birth_ack_allowance: (settings.ack_capacity as usize).saturating_sub(config.window),
            active: config.window,
            view_rebuild_records: settings.view_rebuild_records as usize,
            config,
            idle_ack: Duration::from_millis(
                kyubi_adapter_contract::configuration::PublishingPolicy::default()
                    .idle_ack_ms
                    .get(),
            ),
            tracker: AckTracker::new(position),
            tokens: HashMap::new(),
            persisted: position,
            last_progress: Instant::now(),
            resumed,
            view: CompactedView::new(),
            view_built: false,
            birth_pending: true,
            status: None,
            context_messages: vec![],
        })
    }

    /// Publishes `_status` to `topic` (`kokonoe-meta/<edge>/_status`): online,
    /// retained, at each birth, and registers offline as the transport's
    /// Replace the retained context birth set, rebuilt from sealed cache evidence.
    pub fn set_context(&mut self, messages: Vec<(String, Vec<u8>)>) {
        self.context_messages = messages;
    }
    /// Confirm every context message before the enclosing sealed position is admitted.
    pub async fn publish_context(
        &mut self,
        messages: Vec<(String, Vec<u8>)>,
        retain: bool,
    ) -> bool {
        if retain {
            self.context_messages = messages.clone();
        }
        publish_bounded(
            &mut self.transport,
            messages
                .iter()
                .cloned()
                .map(|(topic, payload)| (topic, payload, retain)),
            &self.config,
            self.config.ack_timeout,
            self.idle_ack,
            0,
            |token| {
                if let Some(seq) = self.tokens.remove(&token) {
                    self.tracker.ack(seq);
                }
            },
        )
        .await
    }
    /// Capture host acknowledgement polling without changing transport protocol policy.
    pub fn with_idle_ack(mut self, interval: std::num::NonZeroU64) -> Self {
        self.idle_ack = Duration::from_millis(interval.get());
        self
    }

    /// will (effective from its next `connect`).
    pub fn with_status(mut self, topic: impl Into<String>) -> Self {
        let topic = topic.into();
        self.transport
            .set_will(&topic, self.encoder.status_payload(false));
        self.status = Some(topic);
        self
    }

    /// The compacted view.
    pub fn view(&self) -> &CompactedView {
        &self.view
    }

    /// How many gaps the encoder still remembers.
    pub fn gap_entries(&self) -> usize {
        self.encoder.gap_entries()
    }

    /// What the position file held on open.
    pub fn resumed(&self) -> &PositionLoad {
        &self.resumed
    }

    /// The persisted position.
    pub fn persisted(&self) -> Option<SeqId> {
        self.persisted
    }

    /// Publishes awaiting `PUBACK` at once from now on, 1 to the window it opened with.
    pub fn set_window(&mut self, window: usize) {
        self.active = window.clamp(1, self.config.window);
    }

    /// Publishes awaiting `PUBACK` at once now.
    pub fn window(&self) -> usize {
        self.active
    }

    /// The transport.
    pub fn transport(&self) -> &T {
        &self.transport
    }

    /// The transport, mutably.
    pub fn transport_mut(&mut self) -> &mut T {
        &mut self.transport
    }

    /// Publishes records after what is already in flight, up to the
    /// window. Returns how many records were read. Stops at the first
    /// publish error; the record is read again next time.
    pub async fn pump(&mut self, log: &mut dyn LogReplay) -> usize {
        if !self.view_built && !self.rebuild_view(log).await {
            return 0;
        }
        let room = self.active.saturating_sub(self.tracker.unacked());
        if room == 0 {
            return 0;
        }
        let batch = match read_batch(log, self.tracker.next_to_read(), room).await {
            Ok(batch) => batch,
            Err(err) => {
                tracing::warn!(error = %err, "kokonoe could not read the log; retrying");
                return 0;
            }
        };
        let mut read = 0;
        for envelope in batch {
            let seq = envelope.id();
            let published = match self.encoder.encode_from_log(&envelope, log, false).await {
                Err(err) => {
                    tracing::warn!(error = %err, seq = seq.get(), "kokonoe could not read projection evidence; retrying");
                    break;
                }
                Ok(None) => false,
                Ok(Some(msg)) => {
                    let latest = Latest::of(envelope.record());
                    let becomes = latest
                        .as_ref()
                        .is_some_and(|l| self.view.retains(&msg.topic, seq, l));
                    let kept = becomes.then(|| msg.payload.clone());
                    match self
                        .transport
                        .publish(&msg.topic, msg.payload, msg.retain && becomes)
                        .await
                    {
                        Ok(token) => {
                            self.tokens.insert(token, seq);
                            self.view.observe(
                                &msg.topic,
                                seq,
                                latest,
                                kept.as_deref().unwrap_or(&[]),
                            );
                            true
                        }
                        Err(err) => {
                            tracing::warn!(error = %err, seq = seq.get(), "kokonoe publish failed; retrying");
                            break;
                        }
                    }
                }
            };
            if self.tracker.register(seq, published).is_err() {
                break;
            }
            read += 1;
        }
        read
    }

    /// Rebuilds the compacted view from the log up to the persisted position,
    /// never past it (see [`read_confirmed`]). Returns whether it finished (a
    /// read error is retried later).
    async fn rebuild_view(&mut self, log: &mut dyn LogReplay) -> bool {
        let mut view = CompactedView::new();
        let mut from = SeqId::FIRST;
        loop {
            let batch = match read_confirmed(log, from, self.persisted, self.view_rebuild_records)
                .await
            {
                Ok(batch) => batch,
                Err(err) => {
                    tracing::warn!(error = %err, "kokonoe could not rebuild its view; retrying");
                    return false;
                }
            };
            let Some(last) = batch.last().map(Envelope::id) else {
                break;
            };
            for envelope in &batch {
                match self.encoder.encode_from_log(envelope, log, true).await {
                    Ok(Some(msg)) => {
                        let latest = Latest::of(envelope.record());
                        view.observe(&msg.topic, envelope.id(), latest, &msg.payload);
                    }
                    Ok(None) => {}
                    Err(err) => {
                        tracing::warn!(error = %err, "kokonoe could not rebuild its view; retrying");
                        return false;
                    }
                }
            }
            match last.next() {
                Ok(next) => from = next,
                Err(_) => break,
            }
        }
        self.view = view;
        self.view_built = true;
        if let Some(position) = self.persisted {
            self.encoder.delivered(position);
        }
        true
    }

    /// Republishes the compacted view retained, then `_status` online
    /// (ADR 0018, Birth). Returns whether every publish was accepted; if
    /// not, birth is retried on the next turn.
    pub async fn birth(&mut self, log: &mut dyn LogReplay) -> bool {
        if !self.view_built && !self.rebuild_view(log).await {
            return false;
        }
        let messages: Vec<(String, Vec<u8>)> = self
            .view
            .entries()
            .map(|(topic, entry)| (topic.to_owned(), entry.payload().to_vec()))
            .chain(self.context_messages.iter().cloned())
            .chain(
                self.status
                    .iter()
                    .map(|topic| (topic.clone(), self.encoder.status_payload(true))),
            )
            .collect();
        let ok = publish_bounded(
            &mut self.transport,
            messages
                .into_iter()
                .map(|(topic, payload)| (topic, payload, true)),
            &self.config,
            self.config.ack_timeout,
            self.idle_ack,
            self.birth_ack_allowance,
            |token| {
                if let Some(seq) = self.tokens.remove(&token) {
                    self.tracker.ack(seq);
                }
            },
        )
        .await;
        if !ok {
            return false;
        }
        tracing::info!(topics = self.view.len(), "kokonoe birth published");
        true
    }

    /// Takes the sessions the transport reported; a new one (`false`)
    /// calls for a birth. A reconnect that kept the session does not.
    fn note_sessions(&mut self) {
        while let Some(present) = self.transport.try_next_session() {
            if !present {
                self.birth_pending = true;
            }
        }
    }

    /// Applies every acknowledgement waiting, then persists if the position
    /// moved.
    pub fn drain_acks(&mut self) {
        while let Some(token) = self.transport.try_next_ack() {
            self.apply(token);
        }
        self.persist();
    }

    /// Waits up to `max` for one acknowledgement, then drains the rest.
    pub async fn wait_for_ack(&mut self, max: Duration) {
        if let Ok(Some(token)) = timeout(max, self.transport.next_ack()).await {
            self.apply(token);
        }
        self.drain_acks();
    }

    /// If publishes have been in flight with no acknowledgement for the
    /// ack timeout, forgets them so they are republished. Returns whether
    /// it did.
    pub fn rewind_if_stalled(&mut self) -> bool {
        if self.tracker.unacked() == 0 || self.last_progress.elapsed() < self.config.ack_timeout {
            return false;
        }
        tracing::warn!(
            in_flight = self.tracker.unacked(),
            position = ?self.tracker.position().map(SeqId::get),
            "kokonoe acknowledgements stalled; republishing from the position"
        );
        self.rewind();
        true
    }

    /// Forgets everything in flight; the next pump republishes from the
    /// position.
    pub fn rewind(&mut self) {
        self.tokens.clear();
        self.tracker.rewind();
        self.last_progress = Instant::now();
    }

    fn apply(&mut self, token: PublishToken) {
        if let Some(seq) = self.tokens.remove(&token) {
            self.tracker.ack(seq);
            self.last_progress = Instant::now();
        }
    }

    fn persist(&mut self) {
        let position = self.tracker.position();
        if position == self.persisted {
            return;
        }
        match self.file.save(&KokonoePosition::new(&self.log, position)) {
            Ok(()) => {
                self.persisted = position;
                if let Some(position) = position {
                    self.encoder.delivered(position);
                }
            }
            Err(err) => {
                tracing::warn!(error = %err, path = %self.file.path().display(), "kokonoe could not persist its position; will retry");
            }
        }
    }

    /// One loop turn: birth if due, pump, then wait for acknowledgements or
    /// new records.
    pub async fn turn(&mut self, log: &mut dyn LogReplay) {
        self.note_sessions();
        if self.birth_pending && self.birth(log).await {
            self.birth_pending = false;
        }
        self.pump(log).await;
        self.drain_acks();
        if self.tracker.unacked() > 0 {
            self.wait_for_ack(self.config.poll).await;
            self.rewind_if_stalled();
        } else {
            self.last_progress = Instant::now();
            sleep(self.config.poll).await;
        }
    }

    /// Whether the view is built and the last birth was published.
    pub fn born(&self) -> bool {
        self.view_built && !self.birth_pending
    }

    /// Step 8, mapping change at start: clears each topic with an empty
    /// retained publish and waits up to `max` for every `PUBACK`. Call it
    /// after `connect`, before the first turn. Returns whether all were
    /// acknowledged.
    pub async fn clear(&mut self, topics: &[String], max: Duration) -> bool {
        let ok = publish_bounded(
            &mut self.transport,
            topics
                .iter()
                .map(|topic| (topic.clone(), Vec::new(), true))
                .collect::<Vec<_>>(),
            &self.config,
            max,
            self.idle_ack,
            0, // Clearing requires every PUBACK before discarding old topics.
            |token| {
                if let Some(seq) = self.tokens.remove(&token) {
                    self.tracker.ack(seq);
                }
            },
        )
        .await;
        if ok {
            tracing::info!(cleared = topics.len(), "kokonoe cleared vacated topics");
        }
        ok
    }

    /// Step 8, clean shutdown: publishes what is left up to the log head
    /// and waits for its acknowledgements, for at most `max`, persisting
    /// as it goes. Returns whether the position reached the head.
    pub async fn drain(&mut self, log: &mut dyn LogReplay, max: Duration) -> bool {
        let deadline = Instant::now() + max;
        loop {
            self.pump(log).await;
            self.drain_acks();
            let head = log.head().map(|h| h.id());
            if self.tracker.unacked() == 0 && self.persisted >= head {
                return true;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            self.wait_for_ack(left.min(self.config.poll)).await;
        }
    }

    /// Step 8, clean shutdown: publishes `_status` offline (retained,
    /// QoS 1), waits up to `max` for its `PUBACK`, then disconnects (also
    /// bounded by `max`). A clean disconnect suppresses the will, so this
    /// is the offline path when Kyubi stops on purpose. Returns whether
    /// the offline message was acknowledged.
    pub async fn go_offline(&mut self, max: Duration) -> bool {
        let mut acked = false;
        if let Some(topic) = self.status.clone() {
            match self
                .transport
                .publish(&topic, self.encoder.status_payload(false), true)
                .await
            {
                Ok(token) => {
                    acked = wait_tokens(
                        &mut self.transport,
                        HashSet::from([token]),
                        max,
                        self.idle_ack,
                        |_| {},
                    )
                    .await;
                }
                Err(err) => {
                    tracing::warn!(error = %err, "kokonoe could not publish _status offline")
                }
            }
        }
        if !acked {
            tracing::warn!("kokonoe _status offline not acknowledged; disconnecting anyway");
        }
        match timeout(max, self.transport.disconnect()).await {
            Ok(Ok(())) => {}
            Ok(Err(err)) => tracing::warn!(error = %err, "kokonoe disconnect failed"),
            Err(_) => tracing::warn!("kokonoe disconnect timed out"),
        }
        acked
    }
}

/// Bounded administrative publication with one deadline for the whole operation.
/// Birth/clear acknowledgements never advance the sealed-data position.
pub(crate) async fn publish_bounded<T: KokonoeTransport>(
    transport: &mut T,
    messages: impl IntoIterator<Item = (String, Vec<u8>, bool)>,
    config: &PublisherConfig,
    max: Duration,
    idle: Duration,
    unconsumed_allowance: usize,
    mut other: impl FnMut(PublishToken),
) -> bool {
    let deadline = Instant::now() + max;
    let mut pending = HashSet::new();
    for (topic, payload, retain) in messages {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        match timeout(left, transport.publish(&topic, payload, retain)).await {
            Ok(Ok(token)) => {
                pending.insert(token);
            }
            _ => return false,
        }
        if pending.len() >= config.window
            && !wait_tokens(
                transport,
                std::mem::take(&mut pending),
                deadline.saturating_duration_since(Instant::now()),
                idle,
                &mut other,
            )
            .await
        {
            return false;
        }
    }
    if pending.len() <= unconsumed_allowance {
        return true;
    }
    wait_tokens(
        transport,
        pending,
        deadline.saturating_duration_since(Instant::now()),
        idle,
        other,
    )
    .await
}

/// Waits up to `max` until every token in `pending` is acknowledged;
/// other acknowledgements go to `other`. Returns whether all arrived.
pub(crate) async fn wait_tokens<T: KokonoeTransport>(
    transport: &mut T,
    mut pending: HashSet<PublishToken>,
    max: Duration,
    idle: Duration,
    mut other: impl FnMut(PublishToken),
) -> bool {
    let deadline = Instant::now() + max;
    while !pending.is_empty() {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        match timeout(left, transport.next_ack()).await {
            Ok(Some(token)) => {
                if !pending.remove(&token) {
                    other(token);
                }
            }
            // Nothing yet, or no session: look again shortly.
            Ok(None) => sleep(left.min(idle)).await,
            Err(_) => return false,
        }
    }
    true
}

/// The next batch of records the destination has confirmed (`seq <= confirmed`),
/// for rebuilding what was already sent. Nothing past the confirmed position is
/// read: the latest of a topic is announced only once the stream reaches it, so a
/// restart with a backlog never shows a newer record before the older ones.
pub(crate) async fn read_confirmed(
    log: &mut dyn LogReplay,
    from: SeqId,
    confirmed: Option<SeqId>,
    max: usize,
) -> Result<Vec<Envelope>, kyubi_core::LogStoreError> {
    let Some(confirmed) = confirmed.filter(|c| from <= *c) else {
        return Ok(vec![]);
    };
    let mut batch = read_batch(log, from, max).await?;
    batch.retain(|e| e.id() <= confirmed);
    Ok(batch)
}

pub(crate) async fn read_batch(
    log: &mut dyn LogReplay,
    from: SeqId,
    max: usize,
) -> Result<Vec<Envelope>, kyubi_core::LogStoreError> {
    let mut stream = log.replay(from);
    let mut batch = Vec::new();
    while batch.len() < max {
        match poll_fn(|cx| Pin::new(&mut stream).poll_next(cx)).await {
            Some(Ok(envelope)) => batch.push(envelope),
            Some(Err(err)) => {
                if batch.is_empty() {
                    return Err(err);
                }
                break;
            }
            None => break,
        }
    }
    Ok(batch)
}

#[async_trait]
impl<T: KokonoeTransport, E: KokonoeEncoder> Sink for KokonoePublisher<T, E> {
    fn position(&self) -> Option<SeqId> {
        self.persisted
    }

    async fn run(
        &mut self,
        log: &mut dyn LogReplay,
        shutdown: BoxFuture<'static, ()>,
    ) -> Result<(), SinkError> {
        let mut shutdown = shutdown;
        loop {
            tokio::select! {
                () = &mut shutdown => break,
                () = self.turn(log) => {}
            }
        }
        self.drain_acks();
        Ok(())
    }
}
