#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use kyubi_core::{
    Chain, ChannelAddress, DeviceId, EdgeId, Envelope, Limit, LogKind, LogStore as _, MonoNs,
    PayloadEncoding, RawReading, Record, RunId, SourceChannel, TimestampMs,
    testing::InMemoryLogStore,
};
use kyubi_profiler::read::Follower;

fn log() -> LogId {
    LogId::raw(EdgeId::new("edge-a").unwrap())
}

fn reading(n: i64) -> Record {
    Record::RawPayload(RawReading {
        channel: SourceChannel {
            device: DeviceId::new("press-1").unwrap(),
            adapter: "simulator".into(),
            address: ChannelAddress::new("D:100").unwrap(),
            encoding: PayloadEncoding::F64Be,
        },
        payload: 1.0_f64.to_be_bytes().to_vec().into(),
        run: RunId::new(1),
        t_wall: TimestampMs::new(1_800_000_000_000 + n),
        t_origin: None,
        t_mono: MonoNs::new(0),
        source_id: None,
        source_quality: None,
        late: None,
    })
}

fn sealed(n: usize) -> Vec<Envelope> {
    let mut chain = Chain::new(log());
    (0..n as i64)
        .map(|i| chain.append(reading(i)).unwrap())
        .collect()
}

#[test]
fn an_intact_log_is_counted_by_kind_with_its_head() {
    let envelopes = sealed(50);
    let mut kept = Kept::new(log());
    assert_eq!(kept.account().check, Check::Empty);
    for e in &envelopes {
        kept.feed(e);
    }
    let account = kept.account();
    assert_eq!(account.records, 50);
    assert_eq!(
        account.kinds,
        vec![KindCount {
            kind: "RawPayload".into(),
            records: 50
        }]
    );
    let last = envelopes.last().unwrap();
    assert_eq!(account.head, Some((50, last.hash().to_string())));
    assert_eq!(account.check, Check::Holds { from: 1 });
}

#[test]
fn a_changed_record_breaks_the_chain_at_its_id_and_counting_goes_on() {
    let envelopes = sealed(20);
    // Record 12 as another chain sealed it: its link to 11 does not hold.
    let mut other = Chain::new(LogId::raw(EdgeId::new("edge-b").unwrap()));
    let forged: Vec<_> = (0..12)
        .map(|i| other.append(reading(i + 1000)).unwrap())
        .collect();
    let mut kept = Kept::new(log());
    for (i, e) in envelopes.iter().enumerate() {
        kept.feed(if i == 11 { &forged[11] } else { e });
    }
    let account = kept.account();
    assert_eq!(account.records, 20);
    let Check::Broken { at, reason } = account.check else {
        panic!("not broken")
    };
    assert_eq!(at, 12);
    assert!(!reason.is_empty());
}

#[test]
fn a_log_whose_older_records_are_gone_is_checked_from_its_first_kept_record() {
    let envelopes = sealed(30);
    let mut kept = Kept::new(log());
    for e in &envelopes[10..] {
        kept.feed(e);
    }
    assert_eq!(kept.account().check, Check::Holds { from: 11 });
    assert_eq!(kept.account().records, 20);
}

#[tokio::test]
async fn a_rebuild_from_the_log_equals_the_account_built_while_it_ran() {
    let mut store = InMemoryLogStore::new(LogId {
        edge: EdgeId::new("edge-a").unwrap(),
        kind: LogKind::Raw,
    });
    let mut live = Kept::new(log());
    let mut follower = Follower::default();
    for chunk in 0..10_i64 {
        store
            .append((0..77).map(|i| reading(chunk * 100 + i)).collect())
            .await
            .unwrap();
        while !follower
            .advance(&mut live, &store, Limit::new(13).unwrap())
            .await
            .unwrap()
            .caught_up
        {}
    }
    let mut rebuilt = Kept::new(log());
    let mut again = Follower::default();
    while !again
        .advance(&mut rebuilt, &store, Limit::new(1000).unwrap())
        .await
        .unwrap()
        .caught_up
    {}
    assert_eq!(rebuilt, live);
    assert_eq!(live.account().records, 770);
    assert_eq!(live.account().check, Check::Holds { from: 1 });
}

#[test]
fn a_kept_account_resumes_to_what_reading_everything_gives() {
    // Audit N11: a start takes up the kept account and checks the chain from where it stood.
    let all = sealed(50);
    let mut whole = Kept::new(log());
    let mut first = Kept::new(log());
    for e in &all[..20] {
        whole.feed(e);
        first.feed(e);
    }
    let mut resumed = Kept::new(log());
    assert!(resumed.resume(&first.save()));
    for e in &all[20..] {
        whole.feed(e);
        resumed.feed(e);
    }
    assert_eq!(resumed, whole);
    assert!(!Kept::new(log()).resume(b"not an account"));
}
