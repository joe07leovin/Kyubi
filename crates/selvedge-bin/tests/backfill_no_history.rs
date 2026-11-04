//! Backfill against a server WITHOUT history (ADR 0015, M2c step 8): `opc-plc`.
//!
//! `selvedge run` reads `opc-plc`'s `StepUp` through a proxy. The proxy cuts the network twice
//! (two reconnects), then the process is stopped and started again (a third, with a `Downtime`
//! gap). `StepUp` has no history (ADR 0015, "Probe result": `AccessLevel` without the
//! HistoryRead bit, `Historizing` false), so every gap must be closed by exactly one
//! `GapRecovery` with outcome `NotRecoverable(NoHistory)` and no values; the capability check
//! answers before any request, so no `HistoryRead` ever reaches the wire; and a gap closed once
//! is never asked for again, whatever the reconnects (no retry storm).
//!
//! Needs Docker, see `support/opc_plc.rs` in the connector crate.

// Test-only file: a failed fixture or step should fail the test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../../selvedge-connectors/tests/support/mod.rs"]
mod support;

mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use common::process::{Process, all_recovered, selvedge};
use selvedge_core::{
    ChannelAddress, DeviceId, EdgeId, GapCause, LogId, NotRecoverableReason, PayloadEncoding,
    Protocol, Record, RecoveryOutcome, SeqId, SourceChannel,
};
use selvedge_wal::{LogMode, Sealing, WalConfig, WalWriter};
use support::proxy::{RecordingProxy, Request};

const STEP_UP: &str = "nsu=http://microsoft.com/Opc/OpcPlc/;s=StepUp";

const EDGE: &str = "edge-no-history";

/// Each network cut.
const CUT: Duration = Duration::from_secs(4);

fn step_up() -> SourceChannel {
    SourceChannel {
        device: DeviceId::new("plc").unwrap(),
        protocol: Protocol::OpcUa,
        address: ChannelAddress::new(STEP_UP).unwrap(),
        encoding: PayloadEncoding::U32Be,
    }
}

fn write_config(dir: &Path, url: &str) -> String {
    let text = format!(
        r#"[edge]
id = "{EDGE}"
log_dir = "{log}"

[[opcua.device]]
id = "plc"
endpoint = "{url}"
security = {{ mode = "none", acknowledge_insecure = true }}
publishing_interval_ms = 500

[[opcua.device.channel]]
node = "{STEP_UP}"
encoding = "u32be"
"#,
        log = dir.join("raw").display()
    );
    let path = dir.join("channels.toml");
    std::fs::write(&path, text).unwrap();
    path.to_str().unwrap().to_owned()
}

/// Waits (at most 90 s) until `read --gaps` lists at least `gaps` gaps and shows every one
/// closed. Returns how many it lists.
async fn until_closed(config: &str, run: &Process, gaps: usize) -> usize {
    let limit = Instant::now() + Duration::from_secs(90);
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let shown = selvedge(&["read", "--gaps", "--last", "100000", "--config", config]);
        let listed = shown.lines().filter(|l| l.contains("GAP:")).count();
        if listed >= gaps && all_recovered(&shown) {
            return listed;
        }
        assert!(
            Instant::now() < limit,
            "the gaps were not closed in time (want {gaps})\n{shown}\nstderr: {}",
            run.stderr()
        );
    }
}

fn now_ms() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_gap_on_a_channel_without_history_is_closed_once_without_a_history_read() {
    let _limit = support::limit::time_limit_of(Duration::from_secs(240));
    let Some(plc) = support::opc_plc::shared() else {
        return;
    };
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let proxy = RecordingProxy::start(plc.addr()).await.unwrap();
    let config = write_config(dir.path(), &proxy.url());

    // First run: two outages, each a reconnect.
    let mut first = Process::start(&["run", "--config", &config]);
    tokio::time::sleep(Duration::from_secs(6)).await;
    let mut gaps = 0;
    for _ in 0..2 {
        proxy.cut();
        tokio::time::sleep(CUT).await;
        proxy.restore();
        gaps = until_closed(&config, &first, gaps + 1).await;
    }
    assert_eq!(first.terminate(), Some(0), "stderr: {}", first.stderr());

    // Second run: a restart, its Downtime gap, and the first run's gaps already closed. Several
    // rescans pass (2 s each) to show nothing is closed twice.
    let mut second = Process::start(&["run", "--config", &config]);
    until_closed(&config, &second, gaps + 1).await;
    tokio::time::sleep(Duration::from_secs(8)).await;
    let stopped_at = now_ms();
    assert_eq!(second.terminate(), Some(0), "stderr: {}", second.stderr());

    // No HistoryRead was ever sent: the capability check closed every gap first.
    let requests = proxy.requests();
    assert!(
        !requests.contains(&Request::Service("HistoryReadRequest".to_owned())),
        "a HistoryRead reached the server without history"
    );
    assert!(!requests.contains(&Request::Service("HistoryUpdateRequest".to_owned())));

    // The log.
    let wal = WalWriter::<Sealing>::open(
        WalConfig::builder(
            dir.path().join("raw"),
            LogId::raw(EdgeId::new(EDGE).unwrap()),
            LogMode::Sealing,
            Arc::new(selvedge_core::testing::RecordingAlarms::new()),
        )
        .build()
        .unwrap(),
    )
    .await
    .unwrap();
    let envelopes = common::replay_all(&wal).await;
    wal.close().await.unwrap();

    let channel = step_up().id();
    let gaps: Vec<(SeqId, selvedge_core::DataGap)> = envelopes
        .iter()
        .filter_map(|e| match e.record() {
            Record::DataGap(g) if g.channel == channel => Some((e.id(), g.clone())),
            _ => None,
        })
        .collect();
    let links: Vec<(SeqId, selvedge_core::GapRecovery)> = envelopes
        .iter()
        .filter_map(|e| match e.record() {
            Record::GapRecovery(r) => Some((e.id(), r.clone())),
            _ => None,
        })
        .collect();
    let disconnected = gaps
        .iter()
        .filter(|(_, g)| g.cause == GapCause::Disconnected)
        .count();
    assert!(disconnected >= 2, "two outages: {gaps:?}");
    assert!(
        gaps.iter().any(|(_, g)| g.cause == GapCause::Downtime),
        "the restart's Downtime gap: {gaps:?}"
    );

    // Each link: no values, NotRecoverable(NoHistory), after its gap, and the only one for it.
    for (link_at, link) in &links {
        assert_eq!(
            link.outcome,
            RecoveryOutcome::NotRecoverable(NotRecoverableReason::NoHistory),
            "{link:?}"
        );
        assert_eq!(link.recovered, None, "{link:?}");
        assert_eq!(link.dedupe, None, "closed without reading: {link:?}");
        assert!(link.gap.seq < *link_at, "the link follows its gap");
        assert!(
            gaps.iter().any(|(at, _)| *at == link.gap.seq),
            "a link of a StepUp gap: {link:?}"
        );
        assert_eq!(
            links.iter().filter(|(_, o)| o.gap == link.gap).count(),
            1,
            "a gap is closed once, whatever the reconnects: {link:?}"
        );
    }
    // Every gap is closed, but for the last stop's own closing gap (no run after it). The gap
    // stays a gap: nothing was recovered.
    for (at, gap) in &gaps {
        let closed = links.iter().any(|(_, l)| l.gap.seq == *at);
        assert!(
            closed || gap.detected_at.get() >= stopped_at - 1_000,
            "gap {at} was left open: {gap:?}"
        );
    }
    assert!(
        links.len() > disconnected,
        "{} links for {} gaps",
        links.len(),
        gaps.len()
    );
    assert!(
        envelopes.iter().all(|e| match e.record() {
            Record::RawPayload(r) => r.late.is_none(),
            _ => true,
        }),
        "nothing was recovered"
    );
}
