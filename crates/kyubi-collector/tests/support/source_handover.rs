//! Deterministic worker isolation and durable boundary tests, without a protocol server.
use super::*;
use crate::run_sources::{self, Worker};
use kyubi_adapter_contract::runtime_config::{ActivationOutcome, RuntimeConfigChange};
use kyubi_core::source_lifecycle::{SourceHistory, SourceTransition};
use kyubi_core::{ActorId, Hash32, Limit, MonoNs, Payload, RawReading, RecordRef};
use tokio::sync::{Notify, oneshot};

struct Control {
    permit: mpsc::Sender<oneshot::Sender<()>>,
    closing: oneshot::Receiver<()>,
    release: Arc<Notify>,
}
fn worker(id: &str, origin: u8, raw: mpsc::Sender<Record>, delay_close: bool) -> (Worker, Control) {
    let device = DeviceId::new(id).unwrap();
    let state = Arc::new(DeviceState::new(
        device.clone(),
        crate::engine_ports::system_clock(),
    ));
    let (permit, mut incoming) = mpsc::channel::<oneshot::Sender<()>>(8);
    let (closing, closed) = oneshot::channel();
    let release = Arc::new(Notify::new());
    let allow = release.clone();
    let observed = state.clone();
    let source = Worker {
        id: device.clone(),
        origin: Hash32::from_bytes([origin; 32]),
        selected: Hash32::from_bytes([1; 32]),
        state,
        launch: Box::new(move |stop, epoch, _| {
            Box::pin(async move {
                let mut channel = kyubi_command_contract::testing::target();
                channel.device = device;
                let reading = |value: i16| {
                    Record::RawPayload(RawReading {
                        channel: channel.clone(),
                        payload: Payload::from(value.to_be_bytes().to_vec()),
                        run: epoch,
                        t_wall: crate::log_view::now(),
                        t_mono: MonoNs::new(value as u64),
                        t_origin: None,
                        source_id: None,
                        source_quality: None,
                        late: None,
                    })
                };
                loop {
                    tokio::select! {biased;()=stop.cancelled()=>break,command=incoming.recv()=>match command {
                        Some(done)=>{if raw.send(reading(1)).await.is_err() {return FeedOutcome::Done;}observed.note(1,None);let _=done.send(());},None=>break,
                    }}
                }
                let _ = closing.send(());
                if delay_close {
                    allow.notified().await;
                }
                // This value models an event already accepted in the adapter's delivery queue.
                let _ = raw.send(reading(999)).await;
                let _ = raw
                    .send(Record::DataGap(DataGap {
                        channel: channel.id(),
                        cause: if observed.reconfiguring.load(Ordering::Acquire) {
                            GapCause::Reconfiguration
                        } else {
                            GapCause::Downtime
                        },
                        last_seen: crate::log_view::now(),
                        detected_at: crate::log_view::now(),
                        lost: None,
                    }))
                    .await;
                FeedOutcome::Done
            })
        }),
    };
    (
        source,
        Control {
            permit,
            closing: closed,
            release,
        },
    )
}
async fn sample(control: &Control) {
    let (tx, rx) = oneshot::channel();
    control.permit.send(tx).await.unwrap();
    rx.await.unwrap();
}
async fn barrier(audit: &mpsc::Sender<crate::run_reload::AuditRequest>) -> RecordRef {
    crate::run_reload::seal_record(
        audit,
        Record::of(&RuntimeConfigChange {
            by: ActorId::new("test").unwrap(),
            at: crate::log_view::now(),
            from: None,
            to: Hash32::from_bytes([2; 32]),
            bundle: None,
            imported: None,
            outcome: ActivationOutcome::Started,
            reason: "test boundary".into(),
        })
        .unwrap(),
        None,
    )
    .await
    .unwrap()
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replacing_one_worker_preserves_the_other_and_seals_its_entire_tail() {
    tokio::time::timeout(Duration::from_secs(10),async {
        let directory=tempfile::tempdir().unwrap();let log=LogId::raw(EdgeId::new("test-edge").unwrap());
        let cfg=WalConfig::builder(directory.path(),log.clone(),LogMode::Sealing,Arc::new(crate::log_view::NoAlarms))
.plaintext("test fixture").build().unwrap();
        let wal=WalWriter::<Sealing>::open(cfg.clone()).await.unwrap();let reader=wal.reader();let policy=BatchPolicy::from(&cfg);
        let stop=CancellationToken::new();let (raw,from_sources)=mpsc::channel(32);let (history,from_backfill)=mpsc::channel(8);let (audit,runtime_requests)=mpsc::channel(8);
        let sealing=tokio::spawn(seal(wal,policy,SealInputs{reporting:None,from_sources,from_backfill,runtime_requests,business_requests:mpsc::channel(1).1,business_index:kyubi_business::business::DurableIndex::new(0),clock:crate::engine_ports::system_clock(),disk:crate::run_disk::Pressure::roomy()},Arc::new(Recent::default()),Arc::new(Counters::default()),stop.clone()));
        let (handle,supervisor)=run_sources::channel(stop.clone(),crate::settings::bootstrap(),crate::engine_ports::system_clock()).unwrap();
        let (first,mut a)=worker("a",1,raw.clone(),true);let (second,b)=worker("b",2,raw.clone(),false);
        let run=tokio::spawn(supervisor.run(vec![first,second],audit.clone(),raw.clone(),history,reader.clone()));
        sample(&a).await;sample(&b).await;handle.ready(&[DeviceId::new("a").unwrap(),DeviceId::new("b").unwrap()],Duration::from_secs(2)).await.unwrap();
        let id=DeviceId::new("a").unwrap();let control=handle.clone();let ending=tokio::spawn(async move{control.stop_devices(vec![id]).await});
        (&mut a.closing).await.unwrap();
        for _ in 0..3 {sample(&b).await;}
        let mark=barrier(&audit).await;
        let before=reader.rows_since_blocking(None,Limit::new(100).unwrap()).unwrap();
        assert_eq!(before.iter().filter(|r|matches!(r.record(),Record::RawPayload(v) if v.channel.device.as_str()=="b")).count(),4);
        assert!(!ending.is_finished(),"the unrelated worker must deliver while a is still draining");
        a.release.notify_one();ending.await.unwrap().unwrap();
        let (replacement,next)=worker("a",3,raw.clone(),false);handle.start(vec![replacement]).await.unwrap();sample(&next).await;
        handle.ready(&[DeviceId::new("a").unwrap()],Duration::from_secs(2)).await.unwrap();barrier(&audit).await;
        let rows=reader.rows_since_blocking(None,Limit::new(100).unwrap()).unwrap();
        let a_closed=rows.iter().find(|r|matches!(r.record(),Record::SourceLifecycle(e) if e.device.as_str()=="a" && matches!(e.transition,SourceTransition::Closed(_)))).unwrap().id();
        assert!(a_closed>mark.seq);
        let tail=rows.iter().find(|r|matches!(r.record(),Record::RawPayload(v) if v.channel.device.as_str()=="a" && v.payload.as_bytes()==999_i16.to_be_bytes())).unwrap();
        assert!(tail.id()<a_closed,"accepted tail must precede the closed epoch marker");
        let b_open=rows.iter().filter(|r|matches!(r.record(),Record::SourceLifecycle(e) if e.device.as_str()=="b" && matches!(e.transition,SourceTransition::Opened))).count();assert_eq!(b_open,1);
        assert!(!rows.iter().any(|r|matches!(r.record(),Record::DataGap(g) if g.channel=={let mut c=kyubi_command_contract::testing::target();c.device=DeviceId::new("b").unwrap();c.id()})));
        let new_open=rows.iter().find(|r|matches!(r.record(),Record::SourceLifecycle(e) if e.device.as_str()=="a" && e.origin==Hash32::from_bytes([3;32]))).unwrap();
        assert!(matches!(new_open.record(),Record::SourceLifecycle(e) if e.history==SourceHistory::ThisEpoch));
        drop(raw);stop.cancel();assert!(run.await.unwrap().unwrap().is_empty());drop(audit);
        sealing.await.unwrap().unwrap().close().await.unwrap();
        let all=reader.rows_since_blocking(None,Limit::new(100).unwrap()).unwrap();assert!(kyubi_core::verify(&log,all).unwrap().is_some());
    }).await.unwrap();
}
#[test]
fn readiness_requires_each_selected_channel() {
    let a = kyubi_command_contract::testing::target().id();
    let mut other = kyubi_command_contract::testing::target();
    other.address = kyubi_core::ChannelAddress::new("s=other").unwrap();
    let b = other.id();
    let state = DeviceState::with_channels(
        DeviceId::new("a").unwrap(),
        [a, b],
        crate::engine_ports::system_clock(),
    );
    state.note(1, Some(a));
    assert!(state.needs_readiness());
    state.note(1, Some(a));
    assert!(state.needs_readiness());
    state.note(1, Some(b));
    assert!(!state.needs_readiness());
}

#[test]
fn partial_readiness_is_explicit_and_still_requires_a_selected_channel() {
    use kyubi_adapter_contract::installed_sources::SourceReadiness;
    let a = kyubi_command_contract::testing::target().id();
    let mut other = kyubi_command_contract::testing::target();
    other.address = kyubi_core::ChannelAddress::new("s=slow").unwrap();
    let state = DeviceState::with_channels(
        DeviceId::new("a").unwrap(),
        [a, other.id()],
        crate::engine_ports::system_clock(),
    )
    .with_readiness(SourceReadiness::Any);
    let mut foreign = kyubi_command_contract::testing::target();
    foreign.address = kyubi_core::ChannelAddress::new("s=foreign").unwrap();
    state.note(1, Some(foreign.id()));
    assert!(state.needs_readiness());
    state.note(1, Some(a));
    assert!(!state.needs_readiness());
}
