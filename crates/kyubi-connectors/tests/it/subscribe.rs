//! Subscriptions against `opc-plc` (ADR 0008, "Session, reconnect and
//! subscriptions" and "Gaps"), through the request-recording proxy. Needs
//! Docker; see `support/opc_plc.rs`.

// Test-only file: a failed fixture or Docker step should fail the test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use kyubi_connectors::SystemClock;
use kyubi_connectors::opcua::{
    DELIVERY_QUEUE_FLOOR, DeviceSubscription, OpcUaDevice, OpcUaDeviceBuilder,
    delivery_queue_minimum,
};
use kyubi_core::{ChannelId, DataGap, GapCause, PayloadEncoding, RawReading, RunId, SourceEvent};
use support::opc_plc::{self, OpcPlc};
use support::proxy::{RecordingProxy, Request};
use support::session::Connected;

const PLC: &str = "http://microsoft.com/Opc/OpcPlc/";

fn plc_node(id: &str) -> String {
    format!("nsu={PLC};s={id}")
}

/// A device on `opc-plc` through a fresh proxy, publishing every 250 ms.
async fn device(
    plc: &OpcPlc,
    channels: impl FnOnce(OpcUaDeviceBuilder) -> OpcUaDeviceBuilder,
) -> (RecordingProxy, OpcUaDevice) {
    let proxy = RecordingProxy::start(plc.addr()).await.unwrap();
    let builder = OpcUaDevice::builder("opc-plc", proxy.url())
        .publishing_interval(Duration::from_millis(250));
    (proxy, channels(builder).build().unwrap())
}

/// Takes events for `period`, or until the subscription ends.
async fn collect(subscription: &mut DeviceSubscription, period: Duration) -> Vec<SourceEvent> {
    let mut events = Vec::new();
    let _ = tokio::time::timeout(period, async {
        while let Some(event) = subscription.next().await {
            events.push(event);
        }
    })
    .await;
    events
}

fn readings_of<'a>(events: &'a [SourceEvent], node: &str) -> Vec<&'a RawReading> {
    events
        .iter()
        .filter_map(|e| match e {
            SourceEvent::Reading(r) if r.channel.address.as_str() == node => Some(r),
            _ => None,
        })
        .collect()
}

fn gaps(events: &[SourceEvent]) -> Vec<&DataGap> {
    events
        .iter()
        .filter_map(|e| match e {
            SourceEvent::Gap(g) => Some(g),
            _ => None,
        })
        .collect()
}

fn u32_of(reading: &RawReading) -> u32 {
    u32::from_be_bytes(reading.payload.as_bytes().try_into().unwrap())
}

async fn subscribe(connected: &Connected, device: &OpcUaDevice) -> DeviceSubscription {
    let subscription = DeviceSubscription::create(
        &connected.session,
        device,
        RunId::new(1),
        Arc::new(SystemClock::new()),
        &HashMap::new(),
    )
    .await
    .unwrap();
    assert_eq!(subscription.rejected(), []);
    subscription
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Docker opc-plc; run python tools/checks.py tests docker"]
async fn changed_values_arrive_each_once() {
    let _limit = support::limit::time_limit();
    let Some(plc) = opc_plc::shared() else {
        return;
    };
    let (proxy, device) = device(plc, |d| {
        d.channel(plc_node("StepUp"), PayloadEncoding::U32Be)
            .channel(plc_node("AlternatingBoolean"), PayloadEncoding::Bool)
            .channel(plc_node("RandomSignedInt32"), PayloadEncoding::I32Be)
    })
    .await;
    let connected = Connected::new(&device, || plc.logs()).await;
    let mut subscription = subscribe(&connected, &device).await;
    // The default queue is sized from the server's revised rates: 250 ms
    // sampling and publishing, so 3 values per publish, times the margin,
    // at least the floor. `opc-plc` reports about every 100 ms whatever
    // the sampling interval (ADR 0008, finding 17), about 8 values per
    // publish; twice one publish (6) dropped 1 value in 2 of 5 runs.
    assert_eq!(
        subscription.delivery_queue_capacity(),
        delivery_queue_minimum(3).get()
    );
    assert_eq!(subscription.delivery_queue_capacity(), DELIVERY_QUEUE_FLOOR);
    let events = collect(&mut subscription, Duration::from_secs(4)).await;
    subscription.delete(&connected.session).await.unwrap();
    connected.close().await;

    // Nothing was lost on our side: the delivery queue dropped nothing. The only gaps allowed are the
    // server's own Overflow gaps: `opc-plc` sets the overflow bit now and
    // then (ADR 0008, finding 17).
    assert_eq!(subscription.overflow().dropped(), 0);
    assert!(
        gaps(&events).iter().all(|g| g.cause == GapCause::Overflow),
        "{:?}",
        gaps(&events)
    );
    // StepUp counts up about ten times a second: each change is reported
    // once, in order, with the source's own timestamp.
    let steps = readings_of(&events, &plc_node("StepUp"));
    assert!(steps.len() >= 3, "{} StepUp readings", steps.len());
    for pair in steps.windows(2) {
        assert!(u32_of(pair[1]) > u32_of(pair[0]), "not a change: {pair:?}");
        assert!(pair[1].t_origin > pair[0].t_origin);
        assert!(pair[1].t_wall >= pair[0].t_wall);
    }
    for reading in &steps {
        assert_eq!(reading.channel.encoding, PayloadEncoding::U32Be);
        assert!(reading.t_origin.is_some());
    }
    // RandomSignedInt32 changes about ten times a second; AlternatingBoolean
    // toggles only every few seconds, so four seconds may show just its
    // current value. Neither is ever reported twice with the same value.
    for (node, at_least) in [("RandomSignedInt32", 2), ("AlternatingBoolean", 1)] {
        let readings = readings_of(&events, &plc_node(node));
        assert!(
            readings.len() >= at_least,
            "{node}: {} readings",
            readings.len()
        );
        for pair in readings.windows(2) {
            assert_ne!(pair[0].payload, pair[1].payload, "{node} repeated a value");
        }
    }
    // On the wire: the subscription services, nothing else.
    let requests = proxy.requests();
    for service in [
        "CreateSubscriptionRequest",
        "CreateMonitoredItemsRequest",
        "PublishRequest",
        "DeleteSubscriptionsRequest",
    ] {
        assert!(
            requests.contains(&Request::Service(service.into())),
            "{service} not sent"
        );
    }
    assert!(
        !requests.iter().any(
            |r| matches!(r, Request::Service(n) if n.starts_with("Write") || n.starts_with("Call"))
        ),
        "{requests:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Docker opc-plc; run python tools/checks.py tests docker"]
async fn unchanged_values_send_nothing() {
    let _limit = support::limit::time_limit();
    let Some(plc) = opc_plc::shared() else {
        return;
    };
    // The server's product name and state never change while it runs.
    let product_name = "i=2261";
    let state = "i=2259";
    let (proxy, device) = device(plc, |d| {
        d.channel(product_name, PayloadEncoding::Utf8)
            .channel(state, PayloadEncoding::I32Be)
    })
    .await;
    let connected = Connected::new(&device, || plc.logs()).await;
    let mut subscription = subscribe(&connected, &device).await;
    let events = collect(&mut subscription, Duration::from_secs(4)).await;
    subscription.delete(&connected.session).await.unwrap();
    connected.close().await;

    // The current value when the item is created, then nothing: sixteen
    // publishing intervals without a single report.
    assert_eq!(readings_of(&events, product_name).len(), 1, "{events:?}");
    assert_eq!(readings_of(&events, state).len(), 1, "{events:?}");
    assert_eq!(events.len(), 2, "{events:?}");
    // The subscription was alive all along: publish requests kept going.
    let publishes = proxy
        .requests()
        .iter()
        .filter(|r| **r == Request::Service("PublishRequest".into()))
        .count();
    assert!(publishes >= 2, "{publishes} publish requests");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Docker opc-plc; run python tools/checks.py tests docker"]
async fn a_slow_consumer_produces_a_counted_gap_never_silence() {
    let _limit = support::limit::time_limit();
    let Some(plc) = opc_plc::shared() else {
        return;
    };
    let nodes = [
        ("StepUp", PayloadEncoding::U32Be),
        ("AlternatingBoolean", PayloadEncoding::Bool),
        ("RandomSignedInt32", PayloadEncoding::I32Be),
        ("RandomUnsignedInt32", PayloadEncoding::U32Be),
        ("FastUInt1", PayloadEncoding::U32Be),
    ];
    let (_proxy, device) = device(plc, |mut d| {
        for (node, encoding) in nodes {
            d = d.channel(plc_node(node), encoding);
        }
        // StepUp and the random nodes change about ten times a second:
        // about 30 values a second, 8 per 250 ms publish. 50 holds any one
        // publish, so a consumer that keeps up loses nothing; four seconds
        // without reading overflow it.
        d.delivery_queue_size(50)
    })
    .await;
    let connected = Connected::new(&device, || plc.logs()).await;
    let mut subscription = subscribe(&connected, &device).await;
    // A configured size is kept as it is.
    assert_eq!(subscription.delivery_queue_capacity(), 50);

    // The consumer does not read for four seconds.
    tokio::time::sleep(Duration::from_secs(4)).await;
    let dropped = subscription.overflow().dropped();
    assert!(dropped > 0, "nothing was dropped");
    // Then it reads everything, and the stream goes on.
    let events = collect(&mut subscription, Duration::from_secs(3)).await;
    subscription.delete(&connected.session).await.unwrap();
    connected.close().await;

    let gaps = gaps(&events);
    assert!(!gaps.is_empty(), "no gap for {dropped} dropped values");
    // Every gap counted is in the stream, and each is an Overflow.
    assert_eq!(gaps.len() as u64, subscription.overflow().gaps());
    assert!(gaps.iter().all(|g| g.cause == GapCause::Overflow));
    assert!(subscription.overflow().dropped() >= gaps.len() as u64);

    // Per channel: the gap sits between the last reading before the drop
    // and the next one after it.
    let ids: HashMap<ChannelId, String> = device
        .channels
        .iter()
        .map(|c| (c.source_channel(&device.id).id(), c.node.to_string()))
        .collect();
    let mut gap_channels = 0;
    for (node, _) in nodes {
        let node = plc_node(node);
        let id = *ids.iter().find(|(_, n)| **n == node).unwrap().0;
        let mut last_reading = None;
        let mut open_gap: Option<&DataGap> = None;
        for event in &events {
            match event {
                SourceEvent::Reading(r) if r.channel.id() == id => {
                    if let Some(gap) = open_gap.take() {
                        assert!(
                            r.t_wall >= gap.detected_at,
                            "{node}: reading before its gap ended"
                        );
                    }
                    last_reading = Some(r.t_wall);
                }
                SourceEvent::Gap(g) if g.channel == id => {
                    if let Some(t) = last_reading {
                        assert_eq!(
                            g.last_seen, t,
                            "{node}: gap does not start at the last reading"
                        );
                    }
                    assert!(g.last_seen <= g.detected_at);
                    open_gap = Some(g);
                    gap_channels += 1;
                }
                _ => {}
            }
        }
    }
    assert!(gap_channels > 0);
    // The stream goes on after the last gap: once the consumer keeps up,
    // nothing more is dropped and StepUp keeps arriving.
    let last_gap = events
        .iter()
        .rposition(|e| matches!(e, SourceEvent::Gap(_)))
        .unwrap();
    let after = readings_of(&events[last_gap..], &plc_node("StepUp"));
    assert!(
        after.len() >= 5,
        "{} StepUp readings after the last gap",
        after.len()
    );
}
