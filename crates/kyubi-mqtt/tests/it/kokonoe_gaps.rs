//! Kokonoe step 6: gaps and backfill through the real encoder (ADR 0018, Gaps):
//! the gap is retained, a backfill moves the view only forward in source
//! time, and the recovery goes to `_recovery`, never retained.
#![allow(clippy::unwrap_used)] // Test-only file: fixtures are valid by construction.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use kyubi_core::testing::{InMemoryLogStore, sample_log};
use kyubi_core::{
    ChannelAddress, DataGap, DeviceId, GapCause, LateDelivery, LogStore, MonoNs, Payload,
    PayloadEncoding, RawReading, Record, RecordRef, RunId, SeqId, SourceChannel, TimestampMs,
};
use kyubi_history_contract::{GapRecovery, RecoveryOutcome};
use kyubi_mqtt::{
    KokonoeProjection, KokonoeTransport, KokonoeTransportError, PointPath, PublishToken, TopicMap,
    TopicTree,
};
use kyubi_mqtt::{KokonoePublisher, PositionFile, PublisherConfig};
use kyubi_payload::MappingVersion;
use serde_json::Value;

const STATE: &str = "kokonoe/_unmapped/plc/ns-2-s-t/state";
const RECOVERY: &str = "kokonoe-meta/_unmapped/plc/ns-2-s-t/_recovery";

#[derive(Clone, Default)]
struct Fake {
    /// Every publish: topic, payload, retain.
    sent: Arc<Mutex<Vec<(String, Value, bool)>>>,
    acks: Arc<Mutex<VecDeque<PublishToken>>>,
    next: u64,
}

impl Fake {
    fn sent(&self) -> Vec<(String, Value, bool)> {
        self.sent.lock().unwrap().clone()
    }
}

#[async_trait]
impl KokonoeTransport for Fake {
    async fn connect(&mut self) -> Result<(), KokonoeTransportError> {
        Ok(())
    }
    fn set_will(&mut self, _topic: &str, _payload: Vec<u8>) {}
    fn try_next_session(&mut self) -> Option<bool> {
        None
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
        let json = serde_json::from_slice(&payload).unwrap();
        self.sent
            .lock()
            .unwrap()
            .push((topic.to_owned(), json, retain));
        self.acks.lock().unwrap().push_back(token);
        Ok(token)
    }
    fn try_next_ack(&mut self) -> Option<PublishToken> {
        self.acks.lock().unwrap().pop_front()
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

fn at(n: u64) -> RecordRef {
    RecordRef {
        log: sample_log(),
        seq: SeqId::new(n).unwrap(),
    }
}

fn value(ms: i64, v: u8, late: Option<LateDelivery>) -> Record {
    Record::RawPayload(RawReading {
        channel: channel(),
        payload: Payload::from(vec![v]),
        run: RunId::new(1),
        t_wall: TimestampMs::new(ms),
        t_mono: MonoNs::new(0),
        t_origin: Some(TimestampMs::new(ms)),
        source_id: None,
        source_quality: None,
        late,
    })
}

fn backfill(ms: i64, v: u8, gap: u64) -> Record {
    value(ms, v, Some(LateDelivery::Backfill { gap: at(gap) }))
}

fn gap(ms: i64) -> Record {
    Record::DataGap(DataGap {
        channel: channel().id(),
        cause: GapCause::Disconnected,
        last_seen: TimestampMs::new(ms - 500),
        detected_at: TimestampMs::new(ms),
        lost: None,
    })
}

fn recovery(gap: u64) -> Record {
    Record::of(&GapRecovery {
        gap: at(gap),
        recovered: None,
        outcome: RecoveryOutcome::Full,
        dedupe: None,
    })
    .unwrap()
}

fn projection() -> KokonoeProjection {
    let c = channel();
    let point = PointPath::unmapped(&c.device, &c.address).unwrap();
    let map = TopicMap::build(TopicTree::default(), [(c.id(), point)]).unwrap();
    KokonoeProjection::new(sample_log(), map, Some(MappingVersion::new(1)))
}

fn open(t: &Fake, file: &PositionFile) -> KokonoePublisher<Fake, KokonoeProjection> {
    let config = PublisherConfig {
        window: 8,
        poll: Duration::from_millis(2),
        ack_timeout: Duration::from_millis(50),
    };
    KokonoePublisher::open(t.clone(), projection(), file.clone(), sample_log(), config).unwrap()
}

async fn turns(
    p: &mut KokonoePublisher<Fake, KokonoeProjection>,
    log: &mut InMemoryLogStore,
    n: usize,
) {
    for _ in 0..n {
        p.turn(log).await;
    }
}

/// (topic, seq, retain) of each publish.
fn summary(sent: &[(String, Value, bool)]) -> Vec<(&str, u64, bool)> {
    sent.iter()
        .map(|(t, j, r)| (t.as_str(), j["seq"].as_u64().unwrap(), *r))
        .collect()
}

#[tokio::test]
async fn gap_retained_backfill_forward_only_recovery_on_its_topic() {
    let dir = tempfile::tempdir().unwrap();
    let file = PositionFile::new(dir.path().join("kokonoe.pos"));
    let mut log = InMemoryLogStore::new(sample_log());
    let t = Fake::default();
    let mut p = open(&t, &file);
    turns(&mut p, &mut log, 2).await;

    // 1 live, 2 gap (detected at 3000), 3 backfill at 2000 (older than the
    // gap), 4 the recovery of gap 2.
    log.append(vec![
        value(1000, 1, None),
        gap(3000),
        backfill(2000, 2, 2),
        recovery(2),
    ])
    .await
    .unwrap();
    turns(&mut p, &mut log, 4).await;

    let sent = t.sent();
    assert_eq!(
        summary(&sent),
        [
            (STATE, 1, true),
            (STATE, 2, true),
            (STATE, 3, false),
            (RECOVERY, 4, false),
        ]
    );
    // The gap: no value, bad, and it is the retained latest.
    assert_eq!(sent[1].1["value"], Value::Null);
    assert_eq!(sent[1].1["quality"], "bad");
    assert_eq!(sent[1].1["gap"]["cause"], "disconnected");
    // The backfill names its gap; it updates history, not the latest.
    assert_eq!(sent[2].1["source"], "backfill");
    assert_eq!(sent[2].1["recovery"]["gapRecord"], at(2).to_string());
    // The recovery is explicit, on `_recovery`.
    assert_eq!(sent[3].1["recovery"]["outcome"]["kind"], "full");
    assert_eq!(sent[3].1["recovery"]["gapRecord"], at(2).to_string());
    assert_eq!(p.view().get(STATE).map(|e| e.seq().get()), Some(2));
    assert_eq!(p.persisted().map(SeqId::get), Some(4));

    // A backfilled value at or after the gap's detection time moves the view.
    log.append(vec![backfill(3000, 3, 2)]).await.unwrap();
    turns(&mut p, &mut log, 3).await;
    assert_eq!(summary(&t.sent()).last(), Some(&(STATE, 5, true)));
    assert_eq!(p.view().get(STATE).map(|e| e.seq().get()), Some(5));
}

#[tokio::test]
async fn a_restart_births_the_gap_not_an_older_backfill_and_routes_the_recovery() {
    let dir = tempfile::tempdir().unwrap();
    let file = PositionFile::new(dir.path().join("kokonoe.pos"));
    let mut log = InMemoryLogStore::new(sample_log());
    log.append(vec![
        value(1000, 1, None),
        gap(3000),
        backfill(2000, 2, 2),
        recovery(2),
    ])
    .await
    .unwrap();
    // A restart with 1..=3 confirmed rebuilds the retained view from them and
    // resolves the recovery from the original sealed gap.
    file.save(&kyubi_adapter_contract::KokonoePosition::new(
        &sample_log(),
        Some(SeqId::new(3).unwrap()),
    ))
    .unwrap();
    let t = Fake::default();
    let mut p = open(&t, &file);
    turns(&mut p, &mut log, 5).await;
    assert_eq!(
        summary(&t.sent()),
        [
            (STATE, 2, true), // birth: the gap, not the older backfill (3)
            (RECOVERY, 4, false),
        ]
    );
}

#[tokio::test]
async fn a_recovery_after_a_restart_past_its_gap_is_published_on_recovery() {
    let dir = tempfile::tempdir().unwrap();
    let file = PositionFile::new(dir.path().join("kokonoe.pos"));
    let mut log = InMemoryLogStore::new(sample_log());
    const GAPS: u64 = 256;
    log.append((1..=GAPS).map(|seq| gap(seq as i64)).collect())
        .await
        .unwrap();
    let t1 = Fake::default();
    let mut p = open(&t1, &file);
    for _ in 0..=GAPS {
        p.turn(&mut log).await;
        assert_eq!(p.gap_entries(), 0);
        if p.persisted().map(SeqId::get) == Some(GAPS) {
            break;
        }
    }
    assert_eq!(p.persisted().map(SeqId::get), Some(GAPS));
    drop(p);

    // Restart past all gaps and seal a recovery referring to the oldest gap.
    log.append(vec![recovery(1)]).await.unwrap();
    let t2 = Fake::default();
    let mut p = open(&t2, &file);
    turns(&mut p, &mut log, 3).await;
    let sent = t2.sent();
    assert_eq!(
        summary(&sent),
        [(STATE, GAPS, true), (RECOVERY, GAPS + 1, false)]
    );
    assert_eq!(sent[1].1["recovery"]["gapRecord"], at(1).to_string());
    assert_eq!(p.persisted().map(SeqId::get), Some(GAPS + 1));
    assert_eq!(p.gap_entries(), 0);
}
