//! The connector through outages (ADR 0008, "Session, reconnect and
//! subscriptions" and "Gaps"): a network cut through the proxy, a server
//! restart, a stall, and shutdown. Against `opc-plc` in Docker; the restart
//! and stall tests get a container of their own.

// Test-only file: a failed fixture or Docker step should fail the test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use std::sync::Arc;
use std::time::Duration;

use kyubi_connectors::SystemClock;
use kyubi_connectors::opcua::{MIN_LIFETIME_COUNT, OpcUaDevice};
use kyubi_core::{ChannelId, DataGap, GapCause, PayloadEncoding, TimestampMs};
use support::opc_plc;
use support::proxy::{RecordingProxy, Request};
use support::running::{Running, Seen, connector, readings, summary};
use tokio::time::Instant;

const PLC: &str = "http://microsoft.com/Opc/OpcPlc/";
const NODES: [(&str, PayloadEncoding); 2] = [
    ("StepUp", PayloadEncoding::U32Be),
    ("RandomSignedInt32", PayloadEncoding::I32Be),
];

fn plc_node(id: &str) -> String {
    format!("nsu={PLC};s={id}")
}

/// The device: StepUp and RandomSignedInt32 through `proxy`, publishing
/// every 250 ms (a stall window of 2.75 s), a gap heartbeat of 1 s and
/// quick reconnects.
fn device(proxy: &RecordingProxy) -> OpcUaDevice {
    let mut builder = OpcUaDevice::builder("opc-plc", proxy.url())
        .publishing_interval(Duration::from_millis(250))
        .reconnect(Duration::from_millis(200), Duration::from_secs(1))
        .timeouts(
            Duration::from_secs(10),
            Duration::from_secs(10),
            Duration::from_secs(5),
        );
    for (node, encoding) in NODES {
        builder = builder.channel(plc_node(node), encoding);
    }
    builder.build().unwrap()
}

fn channel_id(device: &OpcUaDevice, node: &str) -> ChannelId {
    device
        .channels
        .iter()
        .find(|c| c.node.to_string() == plc_node(node))
        .unwrap()
        .source_channel(&device.id)
        .id()
}

fn gaps_of(seen: &[Seen], channel: ChannelId, cause: GapCause) -> Vec<&DataGap> {
    seen.iter()
        .filter_map(|s| match s {
            Seen::Gap(g) if g.channel == channel && g.cause == cause => Some(g),
            _ => None,
        })
        .collect()
}

/// Every channel has had a Disconnected gap and, after its last one in the
/// stream, a reading: it was cut off and is back.
fn every_channel_back(seen: &[Seen], device: &OpcUaDevice) -> bool {
    NODES.iter().all(|(node, _)| {
        let id = channel_id(device, node);
        seen.iter()
            .rposition(|s| matches!(s, Seen::Gap(g) if g.channel == id && g.cause == GapCause::Disconnected))
            .is_some_and(|last_gap| !readings(&seen[last_gap..], id).is_empty())
    })
}

/// Every channel has a reading received after `at`.
fn every_channel_read_after(seen: &[Seen], device: &OpcUaDevice, at: TimestampMs) -> bool {
    NODES.iter().all(|(node, _)| {
        readings(seen, channel_id(device, node))
            .iter()
            .any(|r| r.t_wall > at)
    })
}

fn count(requests: &[Request], name: &str) -> usize {
    requests
        .iter()
        .filter(|r| **r == Request::Service(name.to_owned()))
        .count()
}

fn now() -> TimestampMs {
    use kyubi_connectors::Clock;
    SystemClock::new().wall()
}

/// For each channel, in stream order: the Disconnected gaps detected after
/// `from` all start at the channel's last reading before the first of them
/// (the outage may begin after `from`: a server keeps answering for a
/// moment while it stops); there are at least `at_least` of them (the
/// first, the repeats, the closing one); and a reading follows the last.
/// Returns each channel's closing gap.
fn check_outage(
    seen: &[Seen],
    device: &OpcUaDevice,
    from: TimestampMs,
    at_least: usize,
) -> Vec<DataGap> {
    let mut closing = Vec::new();
    for (node, _) in NODES {
        let id = channel_id(device, node);
        let is_gap = |s: &Seen| {
            matches!(s, Seen::Gap(g) if g.channel == id
                && g.cause == GapCause::Disconnected
                && g.detected_at >= from)
        };
        let first_gap = seen
            .iter()
            .position(is_gap)
            .unwrap_or_else(|| panic!("{node}: no Disconnected gap:\n{}", summary(seen)));
        let last_gap = seen.iter().rposition(is_gap).unwrap();
        let before = readings(&seen[..first_gap], id)
            .into_iter()
            .next_back()
            .unwrap_or_else(|| panic!("{node}: no reading before the outage"));
        let gaps: Vec<&DataGap> = gaps_of(seen, id, GapCause::Disconnected)
            .into_iter()
            .filter(|g| g.detected_at >= from)
            .collect();
        assert!(
            gaps.len() == at_least,
            "{node}: {} Disconnected gaps, wanted {at_least}:\n{}",
            gaps.len(),
            summary(seen)
        );
        for gap in &gaps {
            assert_eq!(
                gap.last_seen, before.t_wall,
                "{node}: gap not from the last reading"
            );
        }
        assert!(
            !readings(&seen[last_gap..], id).is_empty(),
            "{node}: no reading after the outage:\n{}",
            summary(seen)
        );
        closing.push((*gaps.last().unwrap()).clone());
    }
    closing
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Docker opc-plc; run python tools/checks.py tests docker"]
async fn a_network_cut_is_gaps_then_the_same_session_again() {
    let _limit = support::limit::time_limit();
    let Some(plc) = opc_plc::shared() else {
        return;
    };
    let proxy = RecordingProxy::start(plc.addr()).await.unwrap();
    let device = device(&proxy);
    let step_up = channel_id(&device, "StepUp");
    let running = Running::start(device.clone()).await;
    running
        .until(Duration::from_secs(20), "readings", |s| {
            readings(s, step_up).len() >= 3
        })
        .await;

    let cut_at = now();
    proxy.cut();
    tokio::time::sleep(Duration::from_millis(3_500)).await;
    proxy.restore();
    let restored_at = now();
    running
        .until(Duration::from_secs(20), "readings after the cut", |s| {
            every_channel_read_after(s, &device, restored_at)
        })
        .await;
    let seen = running.shutdown().await;

    assert!(
        !seen.iter().any(|s| matches!(s, Seen::Error(_))),
        "{}",
        summary(&seen)
    );
    // The first gap, two or more repeats (1 s heartbeat, 3.5 s down), and
    // the closing one.
    for closing in check_outage(&seen, &device, cut_at, 1) {
        assert!(
            closing.detected_at <= restored_at,
            "loss report must precede recovery"
        );
    }
    // The session was reactivated, not recreated: one CreateSession, a
    // second ActivateSession, and still the one subscription. The readings
    // after the cut (checked above) therefore come from the subscription
    // the server kept, and they only come because the connector triggers
    // publishing after a reactivation (finding 4).
    //
    // Whether a value sampled during the cut arrives depends on timing:
    // `opc-plc` keeps only the newest value per item and flags the rest
    // as discarded, and the first publish after the reconnect may carry a
    // value sampled after it. So that is not checked.
    let requests = proxy.requests();
    assert_eq!(count(&requests, "CreateSessionRequest"), 1, "{requests:?}");
    assert!(
        count(&requests, "ActivateSessionRequest") >= 2,
        "{requests:?}"
    );
    assert_eq!(count(&requests, "CreateSubscriptionRequest"), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Docker opc-plc; run python tools/checks.py tests docker"]
async fn silently_dropped_packets_are_gaps_then_a_new_session() {
    let _limit = support::limit::time_limit();
    let Some(plc) = opc_plc::shared() else {
        return;
    };
    let proxy = RecordingProxy::start(plc.addr()).await.unwrap();
    // The dead session is found within `dead_session` (15 s by default);
    // the stall window is never shorter (ADR 0013, step 6), so there is
    // no Silence gap first.
    let connect = Duration::from_secs(3);
    let mut builder = OpcUaDevice::builder("opc-plc", proxy.url())
        .publishing_interval(Duration::from_millis(250))
        .reconnect(Duration::from_millis(200), Duration::from_secs(1))
        .timeouts(connect, Duration::from_secs(10), Duration::from_secs(2));
    for (node, encoding) in NODES {
        builder = builder.channel(plc_node(node), encoding);
    }
    let device = builder.build().unwrap();
    let step_up = channel_id(&device, "StepUp");
    let running = Running::start(device.clone()).await;
    running
        .until(Duration::from_secs(20), "readings", |s| {
            readings(s, step_up).len() >= 3
        })
        .await;

    // Dark for 15 s: open connections forward nothing and are never
    // closed, and new ones are swallowed. The session is replaced while it
    // is still dark, so the first new attempt is swallowed too and must
    // time out.
    let dropped_at = now();
    proxy.black_hole();
    tokio::time::sleep(Duration::from_secs(15)).await;
    proxy.restore();
    let restored_at = now();
    let restored = Instant::now();
    running
        .until(
            Duration::from_secs(30),
            "readings after the black hole",
            |s| every_channel_read_after(s, &device, restored_at),
        )
        .await;
    let recovery = restored.elapsed();
    let seen = running.shutdown().await;
    eprintln!("every channel read {recovery:?} after traffic flowed again");

    assert!(
        !seen.iter().any(|s| matches!(s, Seen::Error(_))),
        "{}",
        summary(&seen)
    );
    for (node, _) in NODES {
        let id = channel_id(&device, node);
        let last_before = readings(&seen, id)
            .into_iter()
            .rfind(|r| r.t_wall <= dropped_at)
            .unwrap_or_else(|| panic!("{node}: no reading before the black hole"));
        // Once the session is found dead, Disconnected gaps from the last
        // reading, until the new session reads again.
        let disconnected = gaps_of(&seen, id, GapCause::Disconnected);
        assert!(
            disconnected.len() >= 2,
            "{node}: {} Disconnected gaps:\n{}",
            disconnected.len(),
            summary(&seen)
        );
        assert!(
            disconnected
                .iter()
                .all(|g| g.last_seen == last_before.t_wall && g.detected_at > dropped_at),
            "{node}: a Disconnected gap not from its last reading:\n{}",
            summary(&seen)
        );
    }
    // A new session, not the dead one reactivated.
    let requests = proxy.requests();
    assert!(
        count(&requests, "CreateSessionRequest") >= 2,
        "{requests:?}"
    );
    // Once traffic flows, the swallowed attempt times out (connect, 3 s),
    // the next comes within the backoff (at most 1.5 s with jitter), and
    // then the session, subscription and a publish.
    assert!(
        recovery <= connect + Duration::from_secs(4),
        "every channel read {recovery:?} after traffic flowed again"
    );
}

/// ADR 0013, M2b step 1. With the default bound (15 s) and the defaults
/// that used to make it slow (a 1 s publishing interval, so 11 s stall
/// windows, and a 30 s close), a black-holed session is found dead within
/// 15 s, and dropped without a `DeleteSubscriptions` or `CloseSession`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Docker opc-plc; run python tools/checks.py tests docker"]
async fn a_dead_session_is_dropped_within_15_s_without_a_delete() {
    let _limit = support::limit::time_limit();
    let Some(plc) = opc_plc::shared() else {
        return;
    };
    let proxy = RecordingProxy::start(plc.addr()).await.unwrap();
    let close = Duration::from_secs(30);
    let mut builder = OpcUaDevice::builder("opc-plc", proxy.url())
        .publishing_interval(Duration::from_secs(1))
        .reconnect(Duration::from_millis(200), Duration::from_secs(1))
        .timeouts(Duration::from_secs(3), Duration::from_secs(10), close);
    for (node, encoding) in NODES {
        builder = builder.channel(plc_node(node), encoding);
    }
    let device = builder.build().unwrap();
    let dead_after = device.timeouts.dead_session;
    assert_eq!(dead_after, Duration::from_secs(15), "the default bound");
    let step_up = channel_id(&device, "StepUp");
    let running = Running::start(device.clone()).await;
    running
        .until(Duration::from_secs(20), "readings", |s| {
            readings(s, step_up).len() >= 3
        })
        .await;

    let dropped_at = now();
    proxy.black_hole();
    let disconnected = |s: &[Seen]| {
        gaps_of(s, step_up, GapCause::Disconnected)
            .iter()
            .any(|g| g.detected_at > dropped_at)
    };
    running
        .until(
            dead_after + Duration::from_secs(5),
            "the dead session found",
            disconnected,
        )
        .await;
    proxy.restore();
    let restored_at = now();
    running
        .until(
            Duration::from_secs(30),
            "readings after the black hole",
            |s| every_channel_read_after(s, &device, restored_at),
        )
        .await;
    let seen = running.shutdown().await;

    assert!(
        !seen.iter().any(|s| matches!(s, Seen::Error(_))),
        "{}",
        summary(&seen)
    );
    for (node, _) in NODES {
        let id = channel_id(&device, node);
        let last_before = readings(&seen, id)
            .into_iter()
            .rfind(|r| r.t_wall <= dropped_at)
            .unwrap_or_else(|| panic!("{node}: no reading before the black hole"));
        let first = gaps_of(&seen, id, GapCause::Disconnected)
            .into_iter()
            .find(|g| g.detected_at > dropped_at)
            .unwrap_or_else(|| panic!("{node}: no Disconnected gap:\n{}", summary(&seen)));
        // Found dead within the bound (last heard at or before the black
        // hole; a little slack for scheduling), and not before: the last
        // publish came at most one interval earlier.
        let found_after = Duration::from_millis(
            u64::try_from(first.detected_at.get() - dropped_at.get()).unwrap(),
        );
        eprintln!("{node}: found dead {found_after:?} after the black hole");
        assert!(
            found_after <= dead_after + Duration::from_millis(250),
            "{node}: found dead {found_after:?} after the black hole"
        );
        assert!(
            found_after >= dead_after - Duration::from_secs(2),
            "{node}: found dead {found_after:?} after the black hole, before the bound"
        );
        assert_eq!(
            first.last_seen, last_before.t_wall,
            "{node}: the gap does not start from its last reading"
        );
    }
    // Neither a delete nor a close was sent into the black hole; the
    // session's keep-alive reads were, so the proxy saw its traffic.
    let swallowed = proxy.swallowed();
    let sent = |name: &str| swallowed.contains(&Request::Service(name.to_owned()));
    assert!(!sent("DeleteSubscriptionsRequest"), "{swallowed:?}");
    assert!(!sent("CloseSessionRequest"), "{swallowed:?}");
    assert!(sent("ReadRequest"), "{swallowed:?}");
    // And a new session replaced it.
    let requests = proxy.requests();
    assert!(
        count(&requests, "CreateSessionRequest") >= 2,
        "{requests:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Docker opc-plc; run python tools/checks.py tests docker"]
async fn a_subscription_the_server_ended_is_replaced_on_the_same_session() {
    let _limit = support::limit::time_limit();
    support::trace::init();
    let Some(plc) = opc_plc::shared() else {
        return;
    };
    let proxy = RecordingProxy::start(plc.addr()).await.unwrap();
    // The shortest lifetime: 1 s is raised to three keep-alive periods, 30
    // publishing intervals of 100 ms. `opc-plc` raises it again, to its
    // minimum of 10 s (100 intervals; logged at creation). An 11 s cut
    // outlives that, and the server ends the subscription while the
    // session (60 s timeout) survives (ADR 0008, finding 18).
    let mut builder = OpcUaDevice::builder("opc-plc", proxy.url())
        .publishing_interval(Duration::from_millis(100))
        .subscription_lifetime_secs(1)
        .reconnect(Duration::from_millis(200), Duration::from_secs(1))
        .timeouts(
            Duration::from_secs(10),
            Duration::from_secs(10),
            Duration::from_secs(5),
        );
    for (node, encoding) in NODES {
        builder = builder.channel(plc_node(node), encoding);
    }
    let device = builder.build().unwrap();
    assert_eq!(device.subscription_lifetime_count, MIN_LIFETIME_COUNT);
    let step_up = channel_id(&device, "StepUp");
    // Without the watchdog, only the server's StatusChangeNotification can
    // make the connector replace the subscription.
    let running = Running::start_with(connector(device.clone()).without_watchdog_for_tests()).await;
    running
        .until(Duration::from_secs(20), "readings", |s| {
            readings(s, step_up).len() >= 3
        })
        .await;

    proxy.cut();
    tokio::time::sleep(Duration::from_secs(11)).await;
    proxy.restore();
    let restored_at = now();
    running
        .until(Duration::from_secs(30), "readings after the cut", |s| {
            every_channel_read_after(s, &device, restored_at)
        })
        .await;
    let seen = running.shutdown().await;

    assert!(
        !seen.iter().any(|s| matches!(s, Seen::Error(_))),
        "{}",
        summary(&seen)
    );
    // The same session, reactivated; the ended subscription deleted (so
    // the library forgets it) and a new one created after the reactivation.
    let requests = proxy.requests();
    assert_eq!(count(&requests, "CreateSessionRequest"), 1, "{requests:?}");
    assert!(
        count(&requests, "ActivateSessionRequest") >= 2,
        "{requests:?}"
    );
    assert_eq!(
        count(&requests, "CreateSubscriptionRequest"),
        2,
        "{requests:?}"
    );
    let position = |name: &str| {
        requests
            .iter()
            .rposition(|r| *r == Request::Service(name.into()))
            .unwrap_or_else(|| panic!("no {name}: {requests:?}"))
    };
    assert!(position("ActivateSessionRequest") < position("DeleteSubscriptionsRequest"));
    assert!(position("DeleteSubscriptionsRequest") < position("CreateSubscriptionRequest"));
    assert!(position("CreateSubscriptionRequest") < position("CreateMonitoredItemsRequest"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Docker opc-plc; run python tools/checks.py tests docker"]
async fn a_server_restart_rebuilds_the_subscription_by_namespace_uri() {
    let _limit = support::limit::time_limit();
    let Some(plc) = opc_plc::private() else {
        return;
    };
    let plc = Arc::new(plc);
    let proxy = RecordingProxy::start(plc.addr()).await.unwrap();
    let device = device(&proxy);
    let step_up = channel_id(&device, "StepUp");
    let running = Running::start(device.clone()).await;
    running
        .until(Duration::from_secs(20), "readings", |s| {
            readings(s, step_up).len() >= 3
        })
        .await;

    let lost_at = now();
    let restarting = plc.clone();
    tokio::task::spawn_blocking(move || restarting.restart())
        .await
        .unwrap();
    running
        .until(Duration::from_secs(40), "readings after the restart", |s| {
            every_channel_back(s, &device)
        })
        .await;
    let seen = running.shutdown().await;

    assert!(
        !seen.iter().any(|s| matches!(s, Seen::Error(_))),
        "{}",
        summary(&seen)
    );
    // Each channel reads again after its closing gap. The old server
    // process is gone, so those readings come from the items rebuilt below.
    // (Comparing StepUp before and after is not reliable: this container is
    // fresh, so the counter is small before the restart, and it counts up
    // again by the time the new items report.) At least the first gap and
    // the closing one: a restart can take as little as the 1 s heartbeat,
    // so a repeat is not certain here (the cut test checks repeats).
    check_outage(&seen, &device, lost_at, 1);
    // A new session: the old subscription is dropped, the namespace array
    // read again, and the subscription and items created afresh.
    let requests = proxy.requests();
    // While the server restarts, Docker's port forward accepts connections
    // and some reconnect attempts get as far as CreateSession before they
    // fail; the last one succeeds.
    assert!(
        count(&requests, "CreateSessionRequest") >= 2,
        "{requests:?}"
    );
    let second_session = requests
        .iter()
        .rposition(|r| *r == Request::Service("CreateSessionRequest".into()))
        .unwrap();
    let after: Vec<&Request> = requests[second_session..].iter().collect();
    let position = |name: &str| {
        after
            .iter()
            .position(|r| **r == Request::Service(name.into()))
            .unwrap_or_else(|| panic!("no {name} after the second session: {after:?}"))
    };
    assert!(position("ReadRequest") < position("CreateSubscriptionRequest"));
    assert!(position("CreateSubscriptionRequest") < position("CreateMonitoredItemsRequest"));
    assert!(position("DeleteSubscriptionsRequest") < position("CreateSubscriptionRequest"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Docker opc-plc; run python tools/checks.py tests docker"]
async fn the_watchdog_recovers_a_reactivated_session_that_does_not_publish() {
    let _limit = support::limit::time_limit();
    // Without the publish trigger after a reactivation, the library's bug
    // shows (ADR 0008, finding 4): the session is back, nothing is
    // published. The stall watchdog must notice and recover on its own.
    support::trace::init();
    let Some(plc) = opc_plc::shared() else {
        return;
    };
    let proxy = RecordingProxy::start(plc.addr()).await.unwrap();
    let device = device(&proxy);
    let step_up = channel_id(&device, "StepUp");
    let running =
        Running::start_with(connector(device.clone()).without_reactivation_trigger_for_tests())
            .await;
    running
        .until(Duration::from_secs(20), "readings", |s| {
            readings(s, step_up).len() >= 3
        })
        .await;

    let cut_at = now();
    proxy.cut();
    tokio::time::sleep(Duration::from_millis(3_500)).await;
    proxy.restore();
    running
        .until(Duration::from_secs(40), "readings after the cut", |s| {
            every_channel_back(s, &device)
        })
        .await;
    let seen = running.shutdown().await;

    assert!(
        !seen.iter().any(|s| matches!(s, Seen::Error(_))),
        "{}",
        summary(&seen)
    );
    let closing = check_outage(&seen, &device, cut_at, 1);
    for ((node, _), closing) in NODES.iter().zip(closing) {
        // Nothing came after the reconnect until the watchdog stepped in:
        // a Silence gap for the channel, after its closing gap.
        let silence = gaps_of(&seen, channel_id(&device, node), GapCause::Silence)
            .into_iter()
            .any(|g| g.detected_at > closing.detected_at);
        assert!(
            silence,
            "{node}: no Silence gap after the reconnect:\n{}",
            summary(&seen)
        );
    }
}

/// A server that answers nothing for less than the dead-session bound is
/// slow, not stalled (ADR 0013, step 6): no gap, no new subscription, no
/// new session, and every value comes once it answers again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Docker opc-plc; run python tools/checks.py tests docker"]
async fn a_pause_under_the_dead_session_bound_is_only_latency() {
    let _limit = support::limit::time_limit();
    let Some(plc) = opc_plc::private() else {
        return;
    };
    let proxy = RecordingProxy::start(plc.addr()).await.unwrap();
    let device = device(&proxy);
    let step_up = channel_id(&device, "StepUp");
    let running = Running::start(device.clone()).await;
    running
        .until(Duration::from_secs(20), "readings", |s| {
            readings(s, step_up).len() >= 3
        })
        .await;

    // Frozen for 7 s, well past the old 2.75 s stall window and under the
    // 15 s dead-session bound: the connection stays open, nothing is
    // answered, then everything is.
    plc.pause();
    tokio::time::sleep(Duration::from_secs(7)).await;
    plc.unpause();
    let unpaused_at = now();
    running
        .until(Duration::from_secs(30), "readings after the pause", |s| {
            every_channel_read_after(s, &device, unpaused_at)
        })
        .await;
    let seen = running.shutdown().await;

    assert!(
        !seen.iter().any(|s| matches!(s, Seen::Error(_))),
        "{}",
        summary(&seen)
    );
    // No gap but the closing ones at shutdown: the values were late, never
    // missing.
    assert!(
        !seen
            .iter()
            .any(|s| matches!(s, Seen::Gap(g) if g.cause != GapCause::Downtime)),
        "{}",
        summary(&seen)
    );
    // Stopping while connected: a Downtime gap per channel, last of all.
    for (node, _) in NODES {
        let id = channel_id(&device, node);
        let last = seen
            .iter()
            .rposition(
                |s| matches!(s, Seen::Gap(g) if g.channel == id && g.cause == GapCause::Downtime),
            )
            .unwrap_or_else(|| panic!("{node}: no Downtime gap at shutdown"));
        assert!(
            readings(&seen[last..], id).is_empty(),
            "{node}: a reading after it"
        );
    }
    // The same session and subscription throughout.
    let requests = proxy.requests();
    assert_eq!(count(&requests, "CreateSessionRequest"), 1, "{requests:?}");
    assert_eq!(
        count(&requests, "CreateSubscriptionRequest"),
        1,
        "{requests:?}"
    );
    assert_eq!(count(&requests, "DeleteSubscriptionsRequest"), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Docker opc-plc; run python tools/checks.py tests docker"]
async fn shutdown_closes_the_session_and_ends_the_stream() {
    let _limit = support::limit::time_limit();
    let Some(plc) = opc_plc::shared() else {
        return;
    };
    let proxy = RecordingProxy::start(plc.addr()).await.unwrap();
    let device = device(&proxy);
    let step_up = channel_id(&device, "StepUp");
    let running = Running::start(device.clone()).await;
    running
        .until(Duration::from_secs(20), "readings", |s| {
            readings(s, step_up).len() >= 3
        })
        .await;
    let started = Instant::now();
    let seen = running.shutdown().await;

    assert!(
        started.elapsed() < Duration::from_secs(5),
        "shutdown took {:?}",
        started.elapsed()
    );
    // Connected throughout: no Disconnected or Silence gap. (`opc-plc` sets
    // the overflow bit now and then, which is an Overflow gap from the
    // server; that is allowed.)
    assert!(
        !seen.iter().any(|s| matches!(
            s,
            Seen::Error(_)
                | Seen::Gap(DataGap {
                    cause: GapCause::Disconnected | GapCause::Silence,
                    ..
                })
        )),
        "{}",
        summary(&seen)
    );
    // The session is closed, which deletes its subscription on the server,
    // and nothing is sent after that but closing messages. The library
    // sends CloseSession twice, may send the CloseSecureChannel or just
    // drop the connection, and its publish loop may send one last Publish,
    // which the server refuses on a closed session.
    let requests = proxy.requests();
    let closed = requests
        .iter()
        .position(|r| *r == Request::Service("CloseSessionRequest".into()))
        .unwrap_or_else(|| panic!("no CloseSession: {requests:?}"));
    let closing = [
        "CloseSessionRequest",
        "CloseSecureChannelRequest",
        "PublishRequest",
    ];
    assert!(
        requests[closed..]
            .iter()
            .all(|r| matches!(r, Request::Service(n) if closing.contains(&n.as_str()))),
        "after CloseSession: {:?}",
        &requests[closed..]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Docker opc-plc; run python tools/checks.py tests docker"]
async fn shutdown_while_down_records_a_final_gap() {
    let _limit = support::limit::time_limit();
    let Some(plc) = opc_plc::shared() else {
        return;
    };
    let proxy = RecordingProxy::start(plc.addr()).await.unwrap();
    let device = device(&proxy);
    let step_up = channel_id(&device, "StepUp");
    let running = Running::start(device.clone()).await;
    running
        .until(Duration::from_secs(20), "readings", |s| {
            readings(s, step_up).len() >= 3
        })
        .await;
    proxy.cut();
    running
        .until(Duration::from_secs(10), "the first Disconnected gap", |s| {
            s.iter()
                .any(|x| matches!(x, Seen::Gap(g) if g.cause == GapCause::Disconnected))
        })
        .await;
    let stopped_at = now();
    let seen = running.shutdown().await;

    // The stream ends with a Disconnected gap per channel, up to the stop.
    let tail: Vec<&Seen> = seen.iter().rev().take(NODES.len()).collect();
    for item in tail {
        match item {
            Seen::Gap(g) => {
                assert_eq!(g.cause, GapCause::Disconnected);
                assert!(g.detected_at >= stopped_at);
            }
            other => panic!("the stream ends with {other:?}:\n{}", summary(&seen)),
        }
    }
}
