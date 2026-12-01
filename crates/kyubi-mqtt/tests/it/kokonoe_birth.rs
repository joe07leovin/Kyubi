//! Kokonoe step 5: compacted view, retain rule, birth, `_status` (ADR 0018).
#![allow(clippy::unwrap_used)] // Test-only file: fixtures are valid by construction.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use kyubi_core::testing::{InMemoryLogStore, sample_log};
use kyubi_core::{
    ChannelAddress, DataGap, DeviceId, Envelope, GapCause, LogStore, MonoNs, Payload,
    PayloadEncoding, RawReading, Record, RunId, SourceChannel, TimestampMs,
};
use kyubi_mqtt::{
    KokonoePublisher, OutgoingMessage, PositionFile, PublisherConfig, PublisherConfigError,
};
use kyubi_mqtt::{KokonoeTransport, KokonoeTransportError, PublishToken, status_json};

const STATE: &str = "kokonoe/t/state";
const STATUS: &str = "kokonoe-meta/e/_status";

#[derive(Debug, Default)]
struct Broker {
    /// Every publish: topic, payload, retain.
    sent: Vec<(String, String, bool)>,
    acks: VecDeque<PublishToken>,
    sessions: VecDeque<bool>,
    will: Option<(String, Vec<u8>)>,
    hold_acks: bool,
    ack_limit: Option<usize>,
}

#[derive(Clone, Default)]
struct Fake {
    broker: Arc<Mutex<Broker>>,
    next: u64,
}

impl Fake {
    fn sent(&self) -> Vec<(String, String, bool)> {
        self.broker.lock().unwrap().sent.clone()
    }
    fn clear(&self) {
        self.broker.lock().unwrap().sent.clear();
    }
    fn retained(&self) -> Vec<(String, String)> {
        self.sent()
            .into_iter()
            .filter(|(_, _, r)| *r)
            .map(|(t, p, _)| (t, p))
            .collect()
    }
    fn state_publishes(&self) -> Vec<(String, bool)> {
        self.sent()
            .into_iter()
            .filter(|(t, _, _)| t == STATE)
            .map(|(_, p, r)| (p, r))
            .collect()
    }
}

#[async_trait]
impl KokonoeTransport for Fake {
    async fn connect(&mut self) -> Result<(), KokonoeTransportError> {
        Ok(())
    }
    fn set_will(&mut self, topic: &str, payload: Vec<u8>) {
        self.broker.lock().unwrap().will = Some((topic.to_owned(), payload));
    }
    fn try_next_session(&mut self) -> Option<bool> {
        self.broker.lock().unwrap().sessions.pop_front()
    }
    async fn disconnect(&mut self) -> Result<(), KokonoeTransportError> {
        Ok(())
    }
    async fn publish(
        &mut self,
        topic: &str,
        payload: Vec<u8>,
        retain: bool,
    ) -> Result<PublishToken, KokonoeTransportError> {
        let token = PublishToken(self.next);
        self.next += 1;
        let mut b = self.broker.lock().unwrap();
        if b.ack_limit.is_some_and(|limit| b.acks.len() >= limit) {
            return Err(KokonoeTransportError::Publish(Box::new(
                std::io::Error::from(std::io::ErrorKind::WouldBlock),
            )));
        }
        b.sent.push((
            topic.to_owned(),
            String::from_utf8(payload).unwrap(),
            retain,
        ));
        if !b.hold_acks {
            b.acks.push_back(token);
        }
        Ok(token)
    }
    fn try_next_ack(&mut self) -> Option<PublishToken> {
        self.broker.lock().unwrap().acks.pop_front()
    }
    async fn next_ack(&mut self) -> Option<PublishToken> {
        let ack = self.try_next_ack();
        if ack.is_none() {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        ack
    }
    fn session_present(&self) -> Option<bool> {
        Some(true)
    }
}

fn channel() -> SourceChannel {
    SourceChannel {
        device: DeviceId::new("plc").unwrap(),
        adapter: "fixture-a".into(),
        address: ChannelAddress::new("ns=2;s=T").unwrap(),
        encoding: PayloadEncoding::U8,
    }
}

/// A gap on the same channel, detected at `ms`.
fn gap(ms: i64) -> Record {
    Record::DataGap(DataGap {
        channel: channel().id(),
        cause: GapCause::Disconnected,
        last_seen: TimestampMs::new(ms - 500),
        detected_at: TimestampMs::new(ms),
        lost: None,
    })
}

/// A live value with source time `ms`.
fn value(ms: i64) -> Record {
    Record::RawPayload(RawReading {
        channel: channel(),
        payload: Payload::from(vec![1]),
        run: RunId::new(1),
        t_wall: TimestampMs::new(ms),
        t_mono: MonoNs::new(0),
        t_origin: Some(TimestampMs::new(ms)),
        source_id: None,
        source_quality: None,
        late: None,
    })
}

/// Payload is the seq, as a subscriber dedups by; a gap is `gap<seq>`.
fn encoder(envelope: &Envelope) -> Option<OutgoingMessage> {
    let seq = envelope.id().get();
    let payload = match envelope.record() {
        Record::DataGap(_) => format!("gap{seq}"),
        _ => seq.to_string(),
    };
    Some(OutgoingMessage {
        topic: STATE.into(),
        payload: payload.into_bytes(),
        retain: true,
    })
}

type Enc = fn(&Envelope) -> Option<OutgoingMessage>;

fn config() -> PublisherConfig {
    PublisherConfig {
        window: 8,
        poll: Duration::from_millis(2),
        ack_timeout: Duration::from_millis(20),
    }
}

async fn log_with(n: i64) -> InMemoryLogStore {
    let mut log = InMemoryLogStore::new(sample_log());
    log.append((1..=n).map(|i| value(i * 1000)).collect())
        .await
        .unwrap();
    log
}

fn open(t: &Fake, file: &PositionFile) -> KokonoePublisher<Fake, Enc> {
    KokonoePublisher::open(
        t.clone(),
        encoder as Enc,
        file.clone(),
        sample_log(),
        config(),
    )
    .unwrap()
}

/// The destination already confirmed records up to `n`.
fn confirmed(file: &PositionFile, n: u64) {
    file.save(&kyubi_adapter_contract::KokonoePosition::new(
        &sample_log(),
        Some(kyubi_core::SeqId::new(n).unwrap()),
    ))
    .unwrap();
}

async fn turns(p: &mut KokonoePublisher<Fake, Enc>, log: &mut InMemoryLogStore, n: usize) {
    for _ in 0..n {
        p.turn(log).await;
    }
}

#[tokio::test]
async fn resume_from_record_1_publishes_the_log_in_order() {
    let dir = tempfile::tempdir().unwrap();
    // No position file: resume from record 1 although 1..=3 are in the log.
    let file = PositionFile::new(dir.path().join("kokonoe.pos"));
    let mut log = log_with(3).await;
    let t = Fake::default();
    let mut p = open(&t, &file);
    turns(&mut p, &mut log, 5).await;

    // Nothing is confirmed, so birth announces nothing ahead of the stream;
    // each record becomes the retained latest when the stream reaches it.
    assert_eq!(
        t.state_publishes(),
        [("1".into(), true), ("2".into(), true), ("3".into(), true)]
    );
    assert_eq!(p.persisted().map(|s| s.get()), Some(3));

    // A new record past the view is retained.
    log.append(vec![value(4000)]).await.unwrap();
    turns(&mut p, &mut log, 3).await;
    assert_eq!(t.state_publishes().last(), Some(&("4".into(), true)));
}

#[tokio::test]
async fn a_restart_with_a_backlog_never_announces_a_record_ahead_of_older_ones() {
    let dir = tempfile::tempdir().unwrap();
    let file = PositionFile::new(dir.path().join("kokonoe.pos"));
    // Stopped with 2..=3 sealed but only 1 confirmed by the destination.
    confirmed(&file, 1);
    let mut log = log_with(3).await;
    let t = Fake::default();
    let mut p = open(&t, &file);
    turns(&mut p, &mut log, 5).await;
    // Birth repeats the confirmed latest (1); the backlog follows in order.
    assert_eq!(
        t.state_publishes(),
        [("1".into(), true), ("2".into(), true), ("3".into(), true)]
    );
}

#[tokio::test]
async fn a_redelivery_after_the_ack_timeout_is_never_retained() {
    let dir = tempfile::tempdir().unwrap();
    let file = PositionFile::new(dir.path().join("kokonoe.pos"));
    let mut log = log_with(0).await;
    let t = Fake::default();
    let mut p = open(&t, &file);
    turns(&mut p, &mut log, 2).await;
    t.broker.lock().unwrap().hold_acks = true;
    log.append(vec![value(1000)]).await.unwrap();
    // Long enough for the ack timeout to rewind and republish.
    for _ in 0..30 {
        p.turn(&mut log).await;
        if t.state_publishes().len() >= 2 {
            break;
        }
    }
    let publishes = t.state_publishes();
    assert_eq!(publishes[0], ("1".into(), true));
    assert!(publishes.len() >= 2, "{publishes:?}");
    assert!(publishes[1..].iter().all(|(s, r)| s == "1" && !r));
}

#[tokio::test]
async fn birth_on_a_new_session_only_and_status_online_with_offline_will() {
    let dir = tempfile::tempdir().unwrap();
    let file = PositionFile::new(dir.path().join("kokonoe.pos"));
    let mut log = log_with(2).await;
    confirmed(&file, 2);
    let t = Fake::default();
    let mut p = open(&t, &file).with_status(STATUS);
    assert_eq!(
        t.broker.lock().unwrap().will,
        Some((STATUS.into(), status_json(false).into_bytes()))
    );
    turns(&mut p, &mut log, 4).await;
    let online = (STATUS.to_owned(), status_json(true));
    assert_eq!(t.retained(), [(STATE.into(), "2".into()), online.clone()]);

    // A reconnect that kept the session: no birth.
    t.clear();
    t.broker.lock().unwrap().sessions.push_back(true);
    turns(&mut p, &mut log, 2).await;
    assert!(t.sent().is_empty(), "{:?}", t.sent());

    // A new session: the view and `_status` are republished, retained.
    t.broker.lock().unwrap().sessions.push_back(false);
    turns(&mut p, &mut log, 2).await;
    assert_eq!(t.retained(), [(STATE.into(), "2".into()), online]);
}

#[tokio::test]
async fn a_fresh_process_births_at_startup_even_with_the_session_kept() {
    let dir = tempfile::tempdir().unwrap();
    let file = PositionFile::new(dir.path().join("kokonoe.pos"));
    let mut log = log_with(2).await;
    confirmed(&file, 2);
    let t = Fake::default();
    // The broker kept the session: the first connect reports `true`.
    t.broker.lock().unwrap().sessions.push_back(true);
    let mut p = open(&t, &file).with_status(STATUS);
    turns(&mut p, &mut log, 4).await;
    // Startup reconciles the view regardless: view retained, then `_status`.
    let online = (STATUS.to_owned(), status_json(true));
    assert_eq!(t.retained(), [(STATE.into(), "2".into()), online]);
}

#[tokio::test]
async fn a_gap_as_the_newest_event_is_what_the_rebuilt_view_publishes() {
    let dir = tempfile::tempdir().unwrap();
    let file = PositionFile::new(dir.path().join("kokonoe.pos"));
    let mut log = log_with(2).await;
    log.append(vec![gap(3000)]).await.unwrap();
    confirmed(&file, 3);
    let t = Fake::default();
    let mut p = open(&t, &file);
    turns(&mut p, &mut log, 5).await;
    // Birth retains the gap, never the last good value (2).
    assert_eq!(t.state_publishes(), [("gap3".into(), true)]);
}

#[test]
fn window_and_ack_timeout_are_bounded() {
    let ok = PublisherConfig::default();
    assert!(ok.validate().is_ok());
    let bad = |c: PublisherConfig| c.validate().unwrap_err();
    assert_eq!(
        bad(PublisherConfig { window: 0, ..ok }),
        PublisherConfigError::Window(0)
    );
    assert_eq!(
        bad(PublisherConfig { window: 101, ..ok }),
        PublisherConfigError::Window(101)
    );
    let long = Duration::from_secs(601);
    assert_eq!(
        bad(PublisherConfig {
            ack_timeout: long,
            ..ok
        }),
        PublisherConfigError::AckTimeout(long)
    );
    let zero = Duration::ZERO;
    assert_eq!(
        bad(PublisherConfig { poll: zero, ..ok }),
        PublisherConfigError::Poll(zero)
    );
}

#[tokio::test]
async fn birth_and_clearing_many_topics_fit_a_single_unconsumed_acknowledgement() {
    let dir = tempfile::tempdir().unwrap();
    let t = Fake::default();
    t.broker.lock().unwrap().ack_limit = Some(1);
    let settings = kyubi_mqtt::MqttSettings {
        window: 1,
        ack_capacity: 1,
        ..Default::default()
    };
    let mut p = KokonoePublisher::open_with_settings(
        t.clone(),
        encoder as Enc,
        PositionFile::new(dir.path().join("kokonoe.pos")),
        sample_log(),
        PublisherConfig {
            window: 1,
            ..config()
        },
        settings,
    )
    .unwrap()
    .with_status(STATUS);
    let mut log = log_with(3).await;
    assert!(p.birth(&mut log).await);
    assert!(t.broker.lock().unwrap().acks.is_empty());
    assert_eq!(
        p.persisted(),
        None,
        "birth must not advance the sealed-data position"
    );
    let topics = (0..7).map(|n| format!("vacated/{n}")).collect::<Vec<_>>();
    assert!(p.clear(&topics, Duration::from_secs(1)).await);
    assert_eq!(
        t.sent()
            .iter()
            .filter(|(topic, payload, retained)| topics.contains(topic)
                && payload.is_empty()
                && *retained)
            .count(),
        topics.len()
    );
    assert_eq!(
        p.persisted(),
        None,
        "administrative PUBACKs are not data acknowledgements"
    );
}

use crate::common;
#[tokio::test]
async fn json_rebuild_uses_the_captured_history_batch() {
    let mut log = common::ObservedReplay {
        store: log_with(5).await,
        starts: Mutex::default(),
    };
    let fake = Fake::default();
    let dir = tempfile::tempdir().unwrap();
    let file = PositionFile::new(dir.path().join("batch.pos"));
    confirmed(&file, 5);
    let settings = kyubi_mqtt::MqttSettings {
        view_rebuild_records: 2,
        ..Default::default()
    };
    let mut publisher = KokonoePublisher::open_with_settings(
        fake.clone(),
        encoder as Enc,
        file,
        sample_log(),
        config(),
        settings,
    )
    .unwrap();
    publisher.turn(&mut log).await;
    assert!(log.starts.lock().unwrap().starts_with(&[1, 3, 5, 6]));
    assert!(
        fake.retained()
            .iter()
            .any(|(topic, value)| topic == STATE && value == "5")
    );
}
