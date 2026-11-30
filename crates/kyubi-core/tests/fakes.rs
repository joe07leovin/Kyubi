#![expect(
    clippy::unwrap_used,
    reason = "Fixture construction deliberately panics on invalid test data"
)]
//! Behaviour of the test fakes that are not covered by the contract suite.

// Test-only file: fixture helpers may panic on invalid constants.

use std::task::{Context, Poll, Waker};

use kyubi_core::testing::{
    FakeEvent, FakeSource, InMemoryLogStore, collect, sample_log, sample_records,
};
use kyubi_core::{
    BoxFuture, ChannelAddress, DataGap, DeviceId, GapCause, Limit, LogReplay, LogStore, MonoNs,
    Payload, PayloadEncoding, RawReading, Record, RowReader, RunId, SeqId, Source, SourceChannel,
    SourceError, SourceEvent, TimestampMs,
};

fn channel() -> SourceChannel {
    SourceChannel {
        device: DeviceId::new("plc-salts-01").unwrap(),
        adapter: "fixture-b".into(),
        address: ChannelAddress::new("40001").unwrap(),
        encoding: PayloadEncoding::U16Be,
    }
}

fn reading(n: u64) -> RawReading {
    RawReading {
        channel: channel(),
        payload: Payload::from(vec![0, n as u8]),
        run: RunId::new(1),
        t_wall: TimestampMs::new(1_761_739_200_000 + n as i64),
        t_mono: MonoNs::new(n),
        t_origin: None,
        source_id: None,
        source_quality: None,
        late: None,
    }
}

fn gap() -> DataGap {
    DataGap {
        channel: channel().id(),
        cause: GapCause::Disconnected,
        last_seen: TimestampMs::new(1_761_739_200_001),
        detected_at: TimestampMs::new(1_761_739_260_000),
        lost: None,
    }
}

/// A shutdown that never comes.
fn never() -> BoxFuture<'static, ()> {
    Box::pin(std::future::pending())
}

/// A shutdown that has already come.
fn now() -> BoxFuture<'static, ()> {
    Box::pin(std::future::ready(()))
}

#[tokio::test]
async fn fake_source_yields_script_in_order_then_ends() {
    let mut source = FakeSource::new(
        vec![channel()],
        vec![
            FakeEvent::Reading(reading(1)),
            FakeEvent::Gap(gap()),
            FakeEvent::Fail("link down".into()),
            FakeEvent::Reading(reading(2)),
        ],
    );
    source.connect().await.unwrap();
    assert!(source.is_connected());
    assert_eq!(source.browse().await.unwrap(), vec![channel()]);

    let items = collect(source.run(never())).await;
    assert_eq!(items.len(), 4);
    assert_eq!(
        items[0].as_ref().unwrap(),
        &SourceEvent::Reading(reading(1))
    );
    assert_eq!(items[1].as_ref().unwrap(), &SourceEvent::Gap(gap()));
    assert!(matches!(items[2], Err(SourceError::Receive(_))));
    assert_eq!(
        items[3].as_ref().unwrap(),
        &SourceEvent::Reading(reading(2))
    );
    assert!(
        !source.is_closed(),
        "the source ended; nothing was shut down"
    );
}

#[test]
fn fake_source_waits_for_shutdown() {
    let mut source = FakeSource::new(
        vec![channel()],
        vec![
            FakeEvent::Reading(reading(1)),
            FakeEvent::AwaitShutdown,
            FakeEvent::Reading(reading(2)),
        ],
    );
    let mut stream = source.run(never());
    let mut cx = Context::from_waker(Waker::noop());
    assert!(matches!(
        stream.as_mut().poll_next(&mut cx),
        Poll::Ready(Some(Ok(SourceEvent::Reading(_))))
    ));
    assert!(stream.as_mut().poll_next(&mut cx).is_pending());
    assert!(stream.as_mut().poll_next(&mut cx).is_pending());
    drop(stream);
    assert!(!source.is_closed());
}

#[tokio::test]
async fn fake_source_drains_what_it_received_on_shutdown_then_ends() {
    let mut source = FakeSource::new(
        vec![channel()],
        vec![
            FakeEvent::Reading(reading(1)),
            FakeEvent::AwaitShutdown,
            FakeEvent::Reading(reading(2)),
            FakeEvent::Gap(gap()),
        ],
    );
    let items = collect(source.run(now())).await;
    let events: Vec<_> = items.into_iter().map(Result::unwrap).collect();
    assert_eq!(
        events,
        [
            SourceEvent::Reading(reading(1)),
            SourceEvent::Reading(reading(2)),
            SourceEvent::Gap(gap()),
        ]
    );
    assert!(source.is_closed());
}

#[test]
fn source_events_become_their_records() {
    assert_eq!(
        SourceEvent::Reading(reading(1)).into_records().remove(0),
        Record::RawPayload(reading(1))
    );
    assert_eq!(
        SourceEvent::Gap(gap()).into_records().remove(0),
        Record::DataGap(gap())
    );
}

#[tokio::test]
async fn fake_source_passes_connect_error_through() {
    let mut source = FakeSource::new(vec![], vec![]).failing_connect("refused");
    let err = source.connect().await.unwrap_err();
    assert!(matches!(err, SourceError::Connect(ref source) if source.to_string() == "refused"));
    assert!(!source.is_connected());
}

#[tokio::test]
async fn fake_source_works_as_trait_object() {
    let mut sources: Vec<Box<dyn Source>> = vec![Box::new(FakeSource::new(
        vec![],
        vec![FakeEvent::Reading(reading(1))],
    ))];
    assert_eq!(collect(sources[0].run(now())).await.len(), 1);
}

async fn filled_store(n: u64) -> InMemoryLogStore {
    let mut store = InMemoryLogStore::new(sample_log());
    store.append(sample_records(1..n + 1)).await.unwrap();
    store
}

fn ids(rows: &[kyubi_core::Envelope]) -> Vec<u64> {
    rows.iter().map(|e| e.id().get()).collect()
}

#[tokio::test]
async fn rows_since_none_starts_at_first() {
    let store = filled_store(5).await;
    let rows = store
        .rows_since(None, Limit::new(3).unwrap())
        .await
        .unwrap();
    assert_eq!(ids(&rows), [1, 2, 3]);
}

#[tokio::test]
async fn rows_since_is_exclusive_and_respects_limit() {
    let store = filled_store(5).await;
    let since = Some(SeqId::new(2).unwrap());
    let rows = store
        .rows_since(since, Limit::new(2).unwrap())
        .await
        .unwrap();
    assert_eq!(ids(&rows), [3, 4]);
    let rows = store
        .rows_since(since, Limit::new(Limit::MAX).unwrap())
        .await
        .unwrap();
    assert_eq!(ids(&rows), [3, 4, 5]);
}

#[tokio::test]
async fn rows_since_head_is_empty() {
    let store = filled_store(5).await;
    let head = RowReader::head(&store).await.unwrap().unwrap();
    assert_eq!(head.id().get(), 5);
    let rows = store
        .rows_since(Some(head.id()), Limit::new(10).unwrap())
        .await
        .unwrap();
    assert!(rows.is_empty());
}

#[tokio::test]
async fn reader_head_matches_store_head() {
    let store = filled_store(3).await;
    assert_eq!(
        RowReader::head(&store).await.unwrap(),
        LogReplay::head(&store)
    );
    let empty = InMemoryLogStore::new(sample_log());
    assert_eq!(RowReader::head(&empty).await.unwrap(), None);
}
