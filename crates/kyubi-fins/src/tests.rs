#![allow(clippy::unwrap_used)]
use super::*;
use kyubi_core::{GapCause, adapter_source::*, connection_setup::SetupDraft};
use kyubi_source_process::server::{Backend, RequestContext};
use std::{num::NonZeroUsize, sync::atomic::Ordering, time::Duration};
#[path = "../tests/support/mod.rs"]
mod simulator;
fn ctx() -> RequestContext {
    RequestContext {
        request_id: 1,
        reply_bytes: NonZeroUsize::new(65536).unwrap(),
    }
}
fn draft(endpoint: &str, tcp: bool) -> SetupDraft {
    let mut d = settings::declaration(package::ID)
        .unwrap()
        .initial_draft()
        .unwrap();
    for (key, value) in [
        ("endpoint", endpoint),
        ("transport", if tcp { "tcp" } else { "udp" }),
        ("acknowledge_insecure", "true"),
        ("timeout_ms", "100"),
        ("retries", "0"),
        ("poll_ms", "10"),
        ("browse_ranges", "DM0-2"),
    ] {
        d.values.insert(key.into(), value.into());
    }
    d
}
fn channel(address: &str) -> WireChannel {
    address.parse::<point::Point>().unwrap().channel()
}
async fn open(
    d: SetupDraft,
    channels: Vec<WireChannel>,
    purpose: SourcePurpose,
) -> package::Native {
    let mut native = package::Native::new("source".into());
    let result = native
        .handle(
            SourceOperation::Open {
                connection: "source".into(),
                purpose,
                settings: d,
                channels,
            },
            ctx(),
        )
        .await;
    assert!(matches!(result, SourceResult::Opened { .. }), "{result:?}");
    native
}
async fn batch(native: &mut package::Native, limit: usize) -> Vec<WireEvent> {
    let result = tokio::time::timeout(
        Duration::from_secs(5),
        native.handle(SourceOperation::Read { limit }, ctx()),
    )
    .await
    .unwrap();
    let SourceResult::Events { events, .. } = result else {
        panic!("{result:?}");
    };
    events
}
#[tokio::test]
async fn udp_and_tcp_read_exact_words_bits_multiword_metadata_and_no_device_time() {
    for tcp in [false, true] {
        let server = simulator::start(tcp, simulator::Fault::None, 0).await;
        let mut real = channel("DM1");
        real.settings.insert("type".into(), "real".into());
        let mut native = open(
            draft(&server.address, tcp),
            vec![channel("DM0"), real, channel("CIO0.05"), channel("EM1:200")],
            SourcePurpose::Collect,
        )
        .await;
        let events = batch(&mut native, 10).await;
        assert_eq!(events.len(), 4);
        let expected = [
            vec![0x82, 0],
            vec![0x82, 1, 0x82, 2],
            vec![1],
            vec![0xa1, 200],
        ];
        for (event, payload) in events.into_iter().zip(expected) {
            let WireEvent::Reading { sample, .. } = event else {
                panic!()
            };
            assert_eq!(sample.payload, payload);
            assert_eq!(sample.source_time_ms, None);
            assert_eq!(sample.quality, Some(1));
            assert_eq!(sample.status, Some(0));
        }
        let reads = server.state.reads.lock().unwrap().clone();
        let dm = reads.iter().filter(|r| r.code == 0x82).collect::<Vec<_>>();
        assert_eq!(dm.len(), 1);
        assert_eq!((dm[0].word, dm[0].count), (0, 3));
        assert!(reads.iter().any(|r| r.code == 0x30 && r.bit == 5));
        if tcp {
            assert_eq!(server.state.connections.load(Ordering::SeqCst), 1);
        }
    }
}
#[tokio::test]
async fn multiword_point_reassembles_across_bounded_requests() {
    let server = simulator::start(false, simulator::Fault::None, 0).await;
    let mut d = draft(&server.address, false);
    d.values.insert("max_words".into(), "1".into());
    let mut selected = channel("DM1");
    selected.settings.insert("type".into(), "dword".into());
    let mut native = open(d, vec![selected], SourcePurpose::Collect).await;
    let events = batch(&mut native, 1).await;
    assert!(
        matches!(&events[..],[WireEvent::Reading{sample,..}]if sample.payload==[0x82,1,0x82,2])
    );
    let reads = server.state.reads.lock().unwrap();
    assert_eq!(reads.len(), 2);
    assert!(reads.iter().all(|r| r.count == 1));
}
#[tokio::test]
async fn failed_polls_gap_every_point_without_partial_readings_then_recover() {
    for (tcp, fault, cause) in [
        (false, simulator::Fault::Drop, GapCause::Silence),
        (false, simulator::Fault::End, GapCause::Disconnected),
        (false, simulator::Fault::Short, GapCause::Disconnected),
        (true, simulator::Fault::Close, GapCause::Disconnected),
        (true, simulator::Fault::Drop, GapCause::Silence),
        (true, simulator::Fault::End, GapCause::Disconnected),
        (true, simulator::Fault::Short, GapCause::Disconnected),
    ] {
        let server = simulator::start(tcp, fault, 2).await;
        let mut native = open(
            draft(&server.address, tcp),
            vec![channel("DM0"), channel("WR0")],
            SourcePurpose::Collect,
        )
        .await;
        for address in ["DM0", "WR0"] {
            let events = batch(&mut native, 1).await;
            assert!(
                matches!(&events[..],[WireEvent::Gap{channel,cause:code,..}]if channel.address==address&&*code==cause.code()),
                "{events:?}"
            );
        }
        let events = batch(&mut native, 10).await;
        assert_eq!(events.len(), 2);
        assert!(
            events
                .iter()
                .all(|e| matches!(e, WireEvent::Reading { .. }))
        );
        if tcp {
            assert!(server.state.connections.load(Ordering::SeqCst) >= 2);
        }
    }
}
#[tokio::test]
async fn timed_out_request_retries_with_new_sid_and_ignores_stale_sid() {
    for tcp in [false, true] {
        let server = simulator::start(tcp, simulator::Fault::Drop, 1).await;
        let mut d = draft(&server.address, tcp);
        d.values.insert("retries".into(), "1".into());
        let mut native = open(d, vec![channel("DM0")], SourcePurpose::Collect).await;
        assert!(matches!(
            &batch(&mut native, 10).await[..],
            [WireEvent::Reading { .. }]
        ));
        let reads = server.state.reads.lock().unwrap().clone();
        assert_eq!(reads.len(), 2);
        assert_ne!(reads[0].sid, reads[1].sid);
        let server = simulator::start(tcp, simulator::Fault::WrongSid, 1).await;
        let mut native = open(
            draft(&server.address, tcp),
            vec![channel("DM0")],
            SourcePurpose::Collect,
        )
        .await;
        assert!(matches!(
            &batch(&mut native, 10).await[..],
            [WireEvent::Reading { .. }]
        ));
    }
}
#[tokio::test]
async fn browse_describes_controller_and_probes_successful_words_with_bounded_pages() {
    for tcp in [false, true] {
        let server = simulator::start(tcp, simulator::Fault::Unreadable, 0).await;
        let mut d = draft(&server.address, tcp);
        d.values
            .insert("browse_ranges".into(), "DM12-14,CIO0-0".into());
        let mut native = open(d, vec![], SourcePurpose::Browse).await;
        let mut cursor = None;
        let mut channels = Vec::new();
        loop {
            let result = native
                .handle(SourceOperation::Browse { cursor, limit: 1 }, ctx())
                .await;
            let SourceResult::Browsed {
                channels: page,
                names,
                next,
                complete,
                ..
            } = result
            else {
                panic!("{result:?}");
            };
            assert_eq!(page.len(), names.len());
            assert!(page.len() <= 1);
            for name in names {
                assert_eq!(name.properties["controller_model"], "CJ2M-CPU SIM");
                assert_eq!(name.properties["controller_version"], "2.00");
                point::Point::from_channel(&name.channel).unwrap();
            }
            channels.extend(page.into_iter().map(|c| c.address));
            cursor = next;
            if complete {
                break;
            }
        }
        assert_eq!(channels, vec!["CIO0", "DM12", "DM14"]);
        let commands = server.state.commands.lock().unwrap();
        assert!(commands.contains(&[5, 1]));
        assert!(commands.contains(&[6, 1]));
    }
}
#[tokio::test]
async fn setup_refuses_insecure_before_network_and_stop_drains_admitted_poll() {
    let server = simulator::start(false, simulator::Fault::None, 0).await;
    let mut native = package::Native::new("source".into());
    let mut d = draft(&server.address, false);
    d.values
        .insert("acknowledge_insecure".into(), "false".into());
    assert!(matches!(
        native
            .handle(SourceOperation::Validate { settings: d }, ctx())
            .await,
        SourceResult::Failed {
            reason: SourceFailure::Configuration
        }
    ));
    assert!(server.state.commands.lock().unwrap().is_empty());
    let result = native
        .handle(
            SourceOperation::Validate {
                settings: draft(&server.address, false),
            },
            ctx(),
        )
        .await;
    assert!(
        matches!(result, SourceResult::Validated { .. }),
        "{result:?}"
    );
    let mut native = open(
        draft(&server.address, false),
        vec![channel("DM0"), channel("DM1")],
        SourcePurpose::Collect,
    )
    .await;
    assert_eq!(batch(&mut native, 1).await.len(), 1);
    let reads = server.state.reads.lock().unwrap().len();
    native.handle(SourceOperation::StopIntake {}, ctx()).await;
    let result = native
        .handle(SourceOperation::Read { limit: 1 }, ctx())
        .await;
    assert!(matches!(
        result,
        SourceResult::Events { finished: true, .. }
    ));
    assert_eq!(server.state.reads.lock().unwrap().len(), reads);
}
