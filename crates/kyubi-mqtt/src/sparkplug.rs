//! Kokonoe's Sparkplug B publisher (ADR 0018, M6 step 7): the second face.
//!
//! Its own connection (an MQTT connection has one Last Will: here NDEATH
//! with bdSeq), clean session, persisted position and bdSeq file. It only
//! reads the log, so it never blocks the JSON face or ingest.
//!
//! Each `connect`: the next bdSeq is persisted, its NDEATH is registered as
//! the will (QoS 1, not retained), then NBIRTH and the DBIRTHs carry that
//! bdSeq and the current values; then DDATA from the persisted position.
//! Records the face already saw (a replay after a rebirth) go out
//! `is_historical`. If the transport reports a reconnect of its own, the
//! publisher disconnects and connects again under the next bdSeq, so every
//! connection has its own bdSeq and birth. With templates on, a sealed
//! context change that gives new Template definitions is one rebirth (NBIRTH
//! under the same bdSeq, then every DBIRTH) once the layout's pacing window
//! has passed since the first change, however many changes came in it.
//! Every message is QoS 1 (a
//! deliberate deviation from the spec's QoS 0, so the position advances
//! over `PUBACK`s) and never retained.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::{BdSeq, KokonoeTransport, PublishToken, SparkplugFace};
use async_trait::async_trait;
use kyubi_core::{
    AckTracker, BoxFuture, Envelope, KokonoePosition, LogId, LogReplay, SeqId, Sink, SinkError,
    TimestampMs,
};
use tokio::time::{Instant, sleep, timeout};

use crate::position::PositionFile;
use crate::publisher::{
    PublisherConfig, PublisherConfigError, publish_bounded, read_batch, read_confirmed, wait_tokens,
};
use crate::sparkplug_proto::encode;

const MAGIC: &[u8; 4] = b"SWBD";
const VERSION: u8 = 1;

/// The bdSeq file beside a Sparkplug position file: `<position>.bdseq`,
/// `SWBD | version | bdSeq | CRC-32C`, replaced atomically. It holds the
/// bdSeq of the last connect attempt.
#[derive(Debug, Clone)]
pub struct BdSeqFile {
    path: PathBuf,
}

impl BdSeqFile {
    /// The file beside `position`.
    pub fn beside(position: &PositionFile) -> Self {
        let mut name = OsString::from(position.path().as_os_str());
        name.push(".bdseq");
        Self {
            path: PathBuf::from(name),
        }
    }

    /// Its path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The last bdSeq, or `None` if missing or corrupt (logged).
    pub fn load(&self) -> Option<BdSeq> {
        let bytes = match fs::read(&self.path) {
            Ok(b) => b,
            Err(e) => {
                if e.kind() != io::ErrorKind::NotFound {
                    tracing::warn!(path = %self.path.display(), error = %e, "kokonoe bdSeq file unreadable; starting at 0");
                }
                return None;
            }
        };
        let ok = bytes.len() == 10
            && &bytes[..4] == MAGIC
            && bytes[4] == VERSION
            && bytes[6..10] == crc32c::crc32c(&bytes[..6]).to_le_bytes();
        if !ok {
            tracing::warn!(path = %self.path.display(), "kokonoe bdSeq file corrupt; starting at 0");
            return None;
        }
        Some(BdSeq::new(bytes[5]))
    }

    /// Replaces the file with `bd`, atomically.
    pub fn save(&self, bd: BdSeq) -> io::Result<()> {
        let mut bytes = Vec::with_capacity(10);
        bytes.extend_from_slice(MAGIC);
        bytes.push(VERSION);
        bytes.push(bd.get());
        let crc = crc32c::crc32c(&bytes);
        bytes.extend_from_slice(&crc.to_le_bytes());
        let tmp = self.path.with_extension("bdseq.tmp");
        {
            let mut file = File::create(&tmp)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
        }
        kyubi_fs::rename(&tmp, &self.path)?;
        if let Some(dir) = self.path.parent().filter(|d| !d.as_os_str().is_empty()) {
            kyubi_fs::sync_dir(dir)?;
        }
        Ok(())
    }
}

fn system_now() -> TimestampMs {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
    TimestampMs::new(ms)
}

/// Kokonoe's Sparkplug B face over its own [`KokonoeTransport`].
pub struct SparkplugPublisher<T> {
    transport: T,
    face: SparkplugFace,
    file: PositionFile,
    bd_file: BdSeqFile,
    log: LogId,
    config: PublisherConfig,
    idle_ack: Duration,
    birth_ack_allowance: usize,
    view_rebuild_records: usize,
    tracker: AckTracker,
    tokens: HashMap<PublishToken, SeqId>,
    persisted: Option<SeqId>,
    last_progress: Instant,
    view_built: bool,
    connected: bool,
    birth_pending: bool,
    rebirth_at: Option<Instant>,
    broken: bool,
    next_bd: BdSeq,
    current_bd: Option<BdSeq>,
    clock: fn() -> TimestampMs,
    context_messages: Vec<(String, Vec<u8>)>,
}

impl<T: KokonoeTransport> SparkplugPublisher<T> {
    /// A publisher resuming from `file`; its bdSeq file sits beside it and
    /// the next connect uses the stored bdSeq + 1 (0 if none). The
    /// transport must not be connected yet: the publisher connects it.
    pub fn open(
        transport: T,
        face: SparkplugFace,
        file: PositionFile,
        log: LogId,
        config: PublisherConfig,
    ) -> Result<Self, PublisherConfigError> {
        Self::open_with_settings(
            transport,
            face,
            file,
            log,
            config,
            crate::MqttSettings::default(),
        )
    }
    /// Use the component's captured admission for this publishing instance.
    pub fn open_with_settings(
        transport: T,
        face: SparkplugFace,
        file: PositionFile,
        log: LogId,
        config: PublisherConfig,
        settings: crate::MqttSettings,
    ) -> Result<Self, PublisherConfigError> {
        config.validate_with_settings(settings)?;
        let position = file.load(&log).position();
        let bd_file = BdSeqFile::beside(&file);
        let next_bd = bd_file.load().map_or(BdSeq::new(0), BdSeq::next);
        Ok(Self {
            transport,
            face,
            file,
            bd_file,
            log,
            birth_ack_allowance: (settings.ack_capacity as usize).saturating_sub(config.window),
            view_rebuild_records: settings.view_rebuild_records as usize,
            config,
            idle_ack: Duration::from_millis(
                kyubi_core::configuration::PublishingPolicy::default()
                    .idle_ack_ms
                    .get(),
            ),
            tracker: AckTracker::new(position),
            tokens: HashMap::new(),
            persisted: position,
            last_progress: Instant::now(),
            view_built: false,
            connected: false,
            birth_pending: false,
            rebirth_at: None,
            broken: false,
            next_bd,
            current_bd: None,
            clock: system_now,
            context_messages: vec![],
        })
    }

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

    /// Uses `clock` for birth timestamps (tests).
    #[must_use]
    pub fn with_clock(mut self, clock: fn() -> TimestampMs) -> Self {
        self.clock = clock;
        self
    }

    /// The bdSeq of the current connection.
    pub fn current_bd_seq(&self) -> Option<BdSeq> {
        self.current_bd
    }

    /// The face.
    pub fn face(&self) -> &SparkplugFace {
        &self.face
    }

    /// The persisted position.
    pub fn persisted(&self) -> Option<SeqId> {
        self.persisted
    }

    /// The transport.
    pub fn transport(&self) -> &T {
        &self.transport
    }

    /// The transport, mutably.
    pub fn transport_mut(&mut self) -> &mut T {
        &mut self.transport
    }

    async fn rebuild_view(&mut self, log: &mut dyn LogReplay) -> bool {
        let mut from = SeqId::FIRST;
        loop {
            let batch = match read_confirmed(log, from, self.persisted, self.view_rebuild_records)
                .await
            {
                Ok(b) => b,
                Err(err) => {
                    tracing::warn!(error = %err, "kokonoe sparkplug could not rebuild its view; retrying");
                    return false;
                }
            };
            let Some(last) = batch.last().map(Envelope::id) else {
                break;
            };
            for e in &batch {
                self.face.rebuild(e);
            }
            match last.next() {
                Ok(next) => from = next,
                Err(_) => break,
            }
        }
        self.view_built = true;
        true
    }

    /// Persists the next bdSeq, registers its NDEATH as the will and
    /// connects. Returns whether it connected.
    async fn connect(&mut self, log: &mut dyn LogReplay) -> bool {
        if !self.view_built && !self.rebuild_view(log).await {
            return false;
        }
        let bd = self.next_bd;
        if let Err(err) = self.bd_file.save(bd) {
            tracing::warn!(error = %err, path = %self.bd_file.path().display(), "kokonoe could not persist bdSeq; not connecting");
            return false;
        }
        let will = self.face.death(bd);
        self.transport.set_will(&will.topic, encode(&will.payload));
        if let Err(err) = self.transport.connect().await {
            tracing::warn!(error = %err, "kokonoe sparkplug connect failed; retrying");
            return false;
        }
        // The session of this connect; later ones are reconnects.
        while self.transport.try_next_session().is_some() {}
        self.connected = true;
        self.broken = false;
        self.current_bd = Some(bd);
        self.next_bd = bd.next();
        self.birth_pending = true;
        self.rebirth_at = None;
        self.rewind();
        true
    }

    /// Disconnects cleanly; the next turn connects under the next bdSeq.
    async fn drop_connection(&mut self) {
        if let Err(err) = self.transport.disconnect().await {
            tracing::warn!(error = %err, "kokonoe sparkplug disconnect failed");
        }
        self.connected = false;
        self.rewind();
    }

    /// NBIRTH then the DBIRTHs. Returns whether every publish was accepted.
    async fn birth(&mut self) -> bool {
        let Some(bd) = self.current_bd else {
            return false;
        };
        let messages = self.face.birth(bd, (self.clock)());
        if !publish_bounded(
            &mut self.transport,
            messages
                .into_iter()
                .map(|msg| (msg.topic, encode(&msg.payload), false))
                .chain(
                    self.context_messages
                        .iter()
                        .cloned()
                        .map(|(topic, payload)| (topic, payload, true)),
                ),
            &self.config,
            self.config.ack_timeout,
            self.config.poll,
            self.birth_ack_allowance,
            |token| {
                if let Some(seq) = self.tokens.remove(&token) {
                    self.tracker.ack(seq);
                }
            },
        )
        .await
        {
            return false;
        }
        tracing::info!(bd_seq = bd.get(), "kokonoe sparkplug birth published");
        true
    }

    /// Publishes DDATA after what is in flight, up to the window.
    pub async fn pump(&mut self, log: &mut dyn LogReplay) -> usize {
        let room = self.config.window.saturating_sub(self.tracker.unacked());
        if room == 0 {
            return 0;
        }
        let batch = match read_batch(log, self.tracker.next_to_read(), room).await {
            Ok(b) => b,
            Err(err) => {
                tracing::warn!(error = %err, "kokonoe sparkplug could not read the log; retrying");
                return 0;
            }
        };
        let mut read = 0;
        for envelope in batch {
            let seq = envelope.id();
            let published = match self.face.data(&envelope) {
                None => false,
                Some(msg) => match self
                    .transport
                    .publish(&msg.topic, encode(&msg.payload), false)
                    .await
                {
                    Ok(token) => {
                        self.tokens.insert(token, seq);
                        true
                    }
                    Err(err) => {
                        // A seq was spent: reconnect and rebirth.
                        tracing::warn!(error = %err, seq = seq.get(), "kokonoe sparkplug publish failed; reconnecting");
                        self.broken = true;
                        break;
                    }
                },
            };
            if self.tracker.register(seq, published).is_err() {
                break;
            }
            read += 1;
        }
        read
    }

    /// Applies waiting acknowledgements, then persists if the position moved.
    pub fn drain_acks(&mut self) {
        while let Some(token) = self.transport.try_next_ack() {
            self.apply(token);
        }
        let position = self.tracker.position();
        if position == self.persisted {
            return;
        }
        match self.file.save(&KokonoePosition::new(&self.log, position)) {
            Ok(()) => self.persisted = position,
            Err(err) => {
                tracing::warn!(error = %err, path = %self.file.path().display(), "kokonoe sparkplug could not persist its position; will retry");
            }
        }
    }

    fn apply(&mut self, token: PublishToken) {
        if let Some(seq) = self.tokens.remove(&token) {
            self.tracker.ack(seq);
            self.last_progress = Instant::now();
        }
    }

    fn rewind(&mut self) {
        self.tokens.clear();
        self.tracker.rewind();
        self.last_progress = Instant::now();
    }

    /// One loop turn: connect if needed, reconnect on a transport reconnect
    /// or a failed publish, birth if due, pump, wait for acknowledgements.
    pub async fn turn(&mut self, log: &mut dyn LogReplay) {
        if !self.connected {
            if !self.connect(log).await {
                sleep(self.config.poll).await;
            }
            return;
        }
        let mut reconnected = false;
        while self.transport.try_next_session().is_some() {
            reconnected = true;
        }
        if reconnected || self.broken {
            self.drop_connection().await;
            return;
        }
        if let Some(pace) = self.face.rebirth_wanted() {
            let due = *self.rebirth_at.get_or_insert_with(|| Instant::now() + pace);
            if Instant::now() >= due {
                self.rebirth_at = None;
                self.birth_pending = true;
                tracing::info!("kokonoe sparkplug templates changed; rebirth");
            }
        }
        if self.birth_pending {
            if !self.birth().await {
                self.drop_connection().await;
                return;
            }
            self.birth_pending = false;
        }
        self.pump(log).await;
        self.drain_acks();
        if self.tracker.unacked() > 0 {
            if let Ok(Some(token)) = timeout(self.config.poll, self.transport.next_ack()).await {
                self.apply(token);
            }
            self.drain_acks();
            if self.last_progress.elapsed() >= self.config.ack_timeout && self.tracker.unacked() > 0
            {
                tracing::warn!(
                    "kokonoe sparkplug acknowledgements stalled; republishing from the position"
                );
                self.rewind();
            }
        } else {
            self.last_progress = Instant::now();
            sleep(self.config.poll).await;
        }
    }

    /// Step 8, clean shutdown: DDATA for what is left up to the log head,
    /// waiting for acknowledgements for at most `max`. Only while
    /// connected and born. Returns whether the position reached the head.
    pub async fn drain(&mut self, log: &mut dyn LogReplay, max: Duration) -> bool {
        let deadline = Instant::now() + max;
        loop {
            if !self.connected || self.birth_pending || self.broken {
                return false;
            }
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
            if let Ok(Some(token)) =
                timeout(left.min(self.config.poll), self.transport.next_ack()).await
            {
                self.apply(token);
            }
        }
    }

    /// Step 8, clean shutdown: publishes NDEATH with the current session's
    /// bdSeq (QoS 1, not retained), waits up to `max` for its `PUBACK`,
    /// then disconnects (also bounded by `max`). A clean disconnect
    /// suppresses the will, so this is the offline path when Kyubi
    /// stops on purpose. Returns whether NDEATH was acknowledged; `false`
    /// if not connected.
    pub async fn go_offline(&mut self, max: Duration) -> bool {
        let (true, Some(bd)) = (self.connected, self.current_bd) else {
            return false;
        };
        let death = self.face.death(bd);
        let acked = match self
            .transport
            .publish(&death.topic, encode(&death.payload), false)
            .await
        {
            Ok(token) => {
                wait_tokens(
                    &mut self.transport,
                    HashSet::from([token]),
                    max,
                    self.idle_ack,
                    |_| {},
                )
                .await
            }
            Err(err) => {
                tracing::warn!(error = %err, "kokonoe sparkplug could not publish NDEATH");
                false
            }
        };
        if !acked {
            tracing::warn!("kokonoe sparkplug NDEATH not acknowledged; disconnecting anyway");
        }
        match timeout(max, self.transport.disconnect()).await {
            Ok(Ok(())) => {}
            Ok(Err(err)) => tracing::warn!(error = %err, "kokonoe sparkplug disconnect failed"),
            Err(_) => tracing::warn!("kokonoe sparkplug disconnect timed out"),
        }
        self.connected = false;
        acked
    }
}

#[async_trait]
impl<T: KokonoeTransport> Sink for SparkplugPublisher<T> {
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
