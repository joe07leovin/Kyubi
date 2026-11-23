//! Kokonoe step 4: persisted position, resume, at-least-once (ADR 0018).
#![allow(clippy::unwrap_used)] // Test-only file: fixtures are valid by construction.

use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use kyubi_adapter_contract::KokonoePosition;
use kyubi_core::testing::{InMemoryLogStore, sample_log, sample_records};
use kyubi_core::{Envelope, LogId, LogStore, SeqId};
use kyubi_mqtt::{KokonoePublisher, OutgoingMessage, PositionFile, PositionLoad, PublisherConfig};
use kyubi_mqtt::{KokonoeTransport, KokonoeTransportError, PublishToken};

/// What the fake broker saw, shared with the test.
#[derive(Debug, Default)]
struct Broker {
    /// Every delivered payload's seq, in delivery order (duplicates kept).
    delivered: Vec<u64>,
    /// Published but not yet acknowledged, in publish order.
    unacked: VecDeque<(PublishToken, u64)>,
    /// Acknowledgements ready for the publisher.
    acks: VecDeque<PublishToken>,
    /// Broker down: publish fails.
    down: bool,
}

#[derive(Clone, Default)]
struct FakeTransport {
    broker: Arc<Mutex<Broker>>,
    next: u64,
}

impl FakeTransport {
    /// Acknowledges the unacked publishes at `indexes` (into publish order).
    fn ack_seqs(&self, seqs: &[u64]) {
        let mut b = self.broker.lock().unwrap();
        for seq in seqs {
            let i = b.unacked.iter().position(|(_, s)| s == seq).unwrap();
            let (token, _) = b.unacked.remove(i).unwrap();
            b.acks.push_back(token);
        }
    }

    fn ack_all(&self) {
        let seqs: Vec<u64> = self
            .broker
            .lock()
            .unwrap()
            .unacked
            .iter()
            .map(|(_, s)| *s)
            .collect();
        self.ack_seqs(&seqs);
    }

    fn delivered(&self) -> Vec<u64> {
        self.broker.lock().unwrap().delivered.clone()
    }
}

#[async_trait]
impl KokonoeTransport for FakeTransport {
    async fn connect(&mut self) -> Result<(), KokonoeTransportError> {
        Ok(())
    }
    async fn disconnect(&mut self) -> Result<(), KokonoeTransportError> {
        Ok(())
    }
    async fn publish(
        &mut self,
        _topic: &str,
        payload: Vec<u8>,
        _retain: bool,
    ) -> Result<PublishToken, KokonoeTransportError> {
        let mut b = self.broker.lock().unwrap();
        if b.down {
            return Err(KokonoeTransportError::NotConnected);
        }
        let seq: u64 = String::from_utf8(payload).unwrap().parse().unwrap();
        let token = PublishToken(self.next);
        self.next += 1;
        b.delivered.push(seq);
        b.unacked.push_back((token, seq));
        Ok(token)
    }
    fn try_next_ack(&mut self) -> Option<PublishToken> {
        self.broker.lock().unwrap().acks.pop_front()
    }
    async fn next_ack(&mut self) -> Option<PublishToken> {
        let ack = self.try_next_ack();
        if ack.is_none() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        ack
    }
    fn session_present(&self) -> Option<bool> {
        Some(false)
    }
    fn set_will(&mut self, _topic: &str, _payload: Vec<u8>) {}
    fn try_next_session(&mut self) -> Option<bool> {
        None
    }
}

/// Publishes every record; payload is its seq, as a subscriber dedups by.
fn encoder(envelope: &Envelope) -> Option<OutgoingMessage> {
    Some(OutgoingMessage {
        topic: "kokonoe/t/state".into(),
        payload: envelope.id().get().to_string().into_bytes(),
        retain: true,
    })
}

/// Publishes only even seqs.
fn even_encoder(envelope: &Envelope) -> Option<OutgoingMessage> {
    envelope
        .id()
        .get()
        .is_multiple_of(2)
        .then(|| encoder(envelope))
        .flatten()
}

type Enc = fn(&Envelope) -> Option<OutgoingMessage>;

fn config() -> PublisherConfig {
    PublisherConfig {
        window: 8,
        poll: Duration::from_millis(5),
        ack_timeout: Duration::from_millis(50),
    }
}

async fn log_with(n: u64) -> InMemoryLogStore {
    let mut log = InMemoryLogStore::new(sample_log());
    log.append(sample_records(1..n + 1)).await.unwrap();
    log
}

fn open(t: &FakeTransport, file: &PositionFile, enc: Enc) -> KokonoePublisher<FakeTransport, Enc> {
    KokonoePublisher::open(t.clone(), enc, file.clone(), sample_log(), config()).unwrap()
}

fn s(n: u64) -> SeqId {
    SeqId::new(n).unwrap()
}

#[tokio::test]
async fn position_advances_only_over_a_contiguous_acked_run() {
    let dir = tempfile::tempdir().unwrap();
    let file = PositionFile::new(dir.path().join("kokonoe.pos"));
    let mut log = log_with(5).await;
    let t = FakeTransport::default();
    let mut p = open(&t, &file, encoder);

    assert_eq!(p.pump(&mut log).await, 5);
    t.ack_seqs(&[2, 3, 5]);
    p.drain_acks();
    assert_eq!(p.persisted(), None, "1 is unacked: nothing advances");
    assert_eq!(file.load(&sample_log()), PositionLoad::Missing);

    t.ack_seqs(&[1]);
    p.drain_acks();
    assert_eq!(p.persisted(), Some(s(3)), "stops before unacked 4");
    assert_eq!(file.load(&sample_log()), PositionLoad::Restored(Some(s(3))));

    t.ack_seqs(&[4]);
    p.drain_acks();
    assert_eq!(p.persisted(), Some(s(5)));
}

#[tokio::test]
async fn unpublished_records_advance_with_their_neighbours() {
    let dir = tempfile::tempdir().unwrap();
    let file = PositionFile::new(dir.path().join("kokonoe.pos"));
    let mut log = log_with(5).await;
    let t = FakeTransport::default();
    let mut p = open(&t, &file, even_encoder);

    p.pump(&mut log).await;
    assert_eq!(t.delivered(), vec![2, 4]);
    p.drain_acks();
    assert_eq!(p.persisted(), Some(s(1)), "1 is unpublished; 2 is unacked");
    t.ack_seqs(&[4]);
    p.drain_acks();
    assert_eq!(p.persisted(), Some(s(1)));
    t.ack_seqs(&[2]);
    p.drain_acks();
    assert_eq!(p.persisted(), Some(s(5)));
}

#[tokio::test]
async fn crash_between_publish_and_persist_republishes_never_skips() {
    let dir = tempfile::tempdir().unwrap();
    let file = PositionFile::new(dir.path().join("kokonoe.pos"));
    let mut log = log_with(12).await;
    let t = FakeTransport::default();

    // Run 1: everything published, 1..=4 acked and persisted, then 5..=8
    // acked by the broker but the process dies before draining them.
    let mut p = open(&t, &file, encoder);
    p.pump(&mut log).await;
    t.ack_seqs(&[1, 2, 3, 4]);
    p.drain_acks();
    assert_eq!(p.persisted(), Some(s(4)));
    t.ack_seqs(&[5, 6, 7, 8]);
    drop(p); // crash: acks never applied, position never persisted

    // Run 2: resumes after 4, republishes 5.. and finishes.
    let t2 = FakeTransport {
        broker: t.broker.clone(),
        next: 1000,
    };
    t2.broker.lock().unwrap().acks.clear();
    let mut p = open(&t2, &file, encoder);
    assert_eq!(p.resumed(), &PositionLoad::Restored(Some(s(4))));
    for _ in 0..4 {
        p.pump(&mut log).await;
        t2.ack_all();
        p.drain_acks();
    }
    assert_eq!(p.persisted(), Some(s(12)));

    let delivered = t.delivered();
    let unique: BTreeSet<u64> = delivered.iter().copied().collect();
    assert_eq!(unique, (1..=12).collect(), "no seq skipped");
    assert!(delivered.len() > unique.len(), "5..=8 were duplicated");
    // Duplicates are only of records not yet persisted at the crash.
    let dups: BTreeSet<u64> = (1..=12)
        .filter(|n| delivered.iter().filter(|d| *d == n).count() > 1)
        .collect();
    assert!(dups.iter().all(|n| *n > 4));
}

#[tokio::test]
async fn failed_persist_keeps_the_old_position_and_republishes() {
    let dir = tempfile::tempdir().unwrap();
    let missing_dir = dir.path().join("gone");
    let file = PositionFile::new(missing_dir.join("kokonoe.pos"));
    let mut log = log_with(3).await;
    let t = FakeTransport::default();
    let mut p = open(&t, &file, encoder);
    p.pump(&mut log).await;
    t.ack_all();
    p.drain_acks();
    assert_eq!(p.persisted(), None, "save failed: position not claimed");
    std::fs::create_dir(&missing_dir).unwrap();
    p.drain_acks();
    // Nothing new acked, but the retry persists the advanced position.
    assert_eq!(file.load(&sample_log()), PositionLoad::Restored(Some(s(3))));
}

#[tokio::test]
async fn corrupt_missing_or_foreign_file_resumes_from_the_first_record() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kokonoe.pos");
    let file = PositionFile::new(&path);
    let mut log = log_with(3).await;
    let other = LogId::raw(kyubi_core::EdgeId::new("other-edge").unwrap());

    let cases: Vec<(&str, Option<Vec<u8>>)> = vec![
        ("missing", None),
        ("truncated", Some(vec![1, 2, 3])),
        ("bit flip", {
            let mut b = KokonoePosition::new(&sample_log(), Some(s(2)))
                .to_bytes()
                .to_vec();
            b[40] ^= 0x01;
            Some(b)
        }),
        (
            "other log",
            Some(KokonoePosition::new(&other, Some(s(2))).to_bytes().to_vec()),
        ),
    ];
    for (name, bytes) in cases {
        let _ = std::fs::remove_file(&path);
        if let Some(bytes) = bytes {
            std::fs::write(&path, bytes).unwrap();
        }
        let t = FakeTransport::default();
        let mut p = open(&t, &file, encoder);
        match (name, p.resumed()) {
            ("missing", PositionLoad::Missing) | (_, PositionLoad::Untrusted(_)) => {}
            (name, other) => panic!("{name}: did not say so: {other:?}"),
        }
        p.pump(&mut log).await;
        assert_eq!(t.delivered(), vec![1, 2, 3], "{name}: republished from 1");
    }
}

#[tokio::test]
async fn stalled_acks_republish_from_the_position() {
    let dir = tempfile::tempdir().unwrap();
    let file = PositionFile::new(dir.path().join("kokonoe.pos"));
    let mut log = log_with(3).await;
    let t = FakeTransport::default();
    let mut p = open(&t, &file, encoder);
    p.pump(&mut log).await;
    t.ack_seqs(&[1]);
    p.drain_acks();
    // A lost session: 2 and 3 are never acknowledged.
    t.broker.lock().unwrap().unacked.clear();
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert!(p.rewind_if_stalled());
    p.pump(&mut log).await;
    assert_eq!(t.delivered(), vec![1, 2, 3, 2, 3]);
    t.ack_all();
    p.drain_acks();
    assert_eq!(p.persisted(), Some(s(3)));
}

#[tokio::test]
async fn window_bounds_in_flight_publishes() {
    let dir = tempfile::tempdir().unwrap();
    let file = PositionFile::new(dir.path().join("kokonoe.pos"));
    let mut log = log_with(20).await;
    let t = FakeTransport::default();
    let mut p = open(&t, &file, encoder);
    assert_eq!(p.pump(&mut log).await, 8);
    assert_eq!(p.pump(&mut log).await, 0, "window full");
    t.ack_seqs(&[1, 2]);
    p.drain_acks();
    assert_eq!(p.pump(&mut log).await, 2);
}

/// Broker down: the publisher retries on its own task; appends to the WAL
/// through the writer are as fast as with no publisher at all.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn broker_down_never_blocks_or_slows_ingest() {
    use kyubi_core::Sink;
    use kyubi_core::testing::RecordingAlarms;
    use kyubi_wal::{LogMode, WalConfig, WalWriter};

    async fn append_timed(writer: &mut WalWriter<kyubi_wal::Sealing>, from: u64) -> Duration {
        let start = Instant::now();
        for i in 0..50 {
            writer
                .append(sample_records(from + i..from + i + 1))
                .await
                .unwrap();
        }
        start.elapsed()
    }

    let dir = tempfile::tempdir().unwrap();
    let wal_cfg = WalConfig::builder(
        dir.path().join("wal"),
        sample_log(),
        LogMode::Sealing,
        Arc::new(RecordingAlarms::default()),
    )
    .plaintext("test fixture")
    .build()
    .unwrap();
    let mut writer = WalWriter::open(wal_cfg).await.unwrap();
    let baseline = append_timed(&mut writer, 1).await;

    let t = FakeTransport::default();
    t.broker.lock().unwrap().down = true;
    let file = PositionFile::new(dir.path().join("kokonoe.pos"));
    let mut publisher = open(&t, &file, encoder);
    let mut reader = writer.reader();
    let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();
    let task = tokio::spawn(async move {
        let shutdown = Box::pin(async move {
            let _ = stop_rx.await;
        });
        publisher.run(&mut reader, shutdown).await.unwrap();
        publisher
    });

    let with_down_broker = append_timed(&mut writer, 51).await;
    assert!(
        with_down_broker < baseline * 3 + Duration::from_millis(200),
        "ingest slowed: {with_down_broker:?} vs {baseline:?}"
    );
    assert_eq!(
        writer.reader().durable_head().unwrap().unwrap().id(),
        s(100)
    );

    // Broker back: everything ingested meanwhile is published, none skipped.
    t.broker.lock().unwrap().down = false;
    let log = sample_log();
    let deadline = Instant::now() + Duration::from_secs(10);
    while file.load(&log).position() != Some(s(100)) && Instant::now() < deadline {
        t.ack_all();
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    stop_tx.send(()).unwrap();
    let publisher = task.await.unwrap();
    let unique: BTreeSet<u64> = t.delivered().into_iter().collect();
    assert_eq!(unique, (1..=100).collect());
    assert_eq!(publisher.persisted(), Some(s(100)));
    writer.close().await.unwrap();
}
