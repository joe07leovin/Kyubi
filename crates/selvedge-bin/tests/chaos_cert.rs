//! Chaos: the client certificate expires mid-session (ADR 0013, M2b step
//! 11).
//!
//! `opc-plc`'s `StepUp` (sampled on every change) → the OPC UA source, over
//! SignAndEncrypt with the strongest policy → `WalWriter`. Selvedge's own
//! certificate is made to expire `LIFE` after the pipeline starts; it is
//! replaced `EXPIRED` after that, as an operator would
//! (`selvedge cert create --replace`).
//!
//! What must hold: `ClientCertificateExpiring` (warning) when the session
//! starts and `ClientCertificateExpired` (critical) at the expiry, each
//! once; the session closed at the expiry and no new one opened with the
//! expired certificate (no reading received between the expiry and the
//! replacement); the expiry reported on the stream; `Disconnected` gaps
//! meanwhile; readings again once replaced, without a restart; the chain
//! verifies and the oracle passes (each value once, in order, gaps exactly
//! where values are missing).
//!
//! No proxy: the channel is encrypted. Not in the per-commit gate: about
//! a minute. Run it with
//!
//! ```text
//! cargo test -p selvedge-bin --test chaos_cert -- --ignored --nocapture
//! ```
//!
//! Needs Docker.

// Test-only file: a failed fixture or Docker step should fail the test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../../selvedge-connectors/tests/support/mod.rs"]
mod support;

mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use common::chaos::{context, readings};
use common::{Pipeline, replay_all};
use selvedge_connectors::opcua::{
    DEFAULT_VALIDITY_DAYS, OpcUaDevice, OpcUaSource, ReadOnlySession, SessionError,
    application_uri, create_client_certificate,
};
use selvedge_connectors::{Clock as _, SystemClock};
use selvedge_core::testing::RecordingAlarms;
use selvedge_core::testing::sawtooth::Sawtooth;
use selvedge_core::{
    AlarmKind, EdgeId, LogId, LogReplay as _, PayloadEncoding, Record, RunId, Severity,
    TimestampMs, verify,
};
use selvedge_wal::{LogMode, Sealing, WalConfig, WalWriter};

const STEP_UP: &str = "nsu=http://microsoft.com/Opc/OpcPlc/;s=StepUp";

/// How long the short-lived client certificate is valid after the pipeline
/// starts.
const LIFE: Duration = Duration::from_secs(20);

/// How long it stays expired before it is replaced.
const EXPIRED: Duration = Duration::from_secs(15);

/// How long after the replacement readings must be back: the reconnect
/// backoff is at most a second.
const BACK_WITHIN: Duration = Duration::from_secs(20);

/// Slack around the expiry: the check wakes at it, closing takes a moment.
const SLACK_MS: i64 = 2_000;

fn edge() -> EdgeId {
    EdgeId::new("edge-test").unwrap()
}

fn real_now() -> TimestampMs {
    SystemClock::new().wall()
}

/// Trusts the server's certificate, as an operator would: one refused
/// connect puts it in `rejected/`; it is moved to `trusted/`.
async fn trust_server(device: &OpcUaDevice, pki: &Path) {
    match ReadOnlySession::connect(device, &edge()).await {
        Err(SessionError::ServerCertificateUntrusted { file, .. }) => {
            std::fs::rename(&file, pki.join("trusted").join(file.file_name().unwrap())).unwrap();
        }
        Err(other) => panic!("expected ServerCertificateUntrusted, got {other:?}"),
        Ok(_) => panic!("connected before the server certificate was trusted"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "chaos, about a minute: run with --ignored (ADR 0013)"]
async fn an_expired_client_certificate_closes_the_session_until_it_is_replaced() {
    support::trace::init();
    let _limit = support::limit::time_limit_of(Duration::from_secs(300));
    let Some(plc) = support::opc_plc::shared() else {
        return;
    };
    let pki = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let device = OpcUaDevice::builder("plc", format!("opc.tcp://{}", plc.addr()))
        .secured_strongest(true, pki.path())
        .publishing_interval(Duration::from_millis(500))
        .reconnect(Duration::from_millis(200), Duration::from_secs(1))
        .channel_every(STEP_UP, PayloadEncoding::U32Be, Duration::ZERO)
        .build()
        .unwrap();
    let step_up = device.channels[0].source_channel(&device.id).id();
    create_client_certificate(&device, &edge(), 1, false).unwrap();
    trust_server(&device, pki.path()).await;

    // The short-lived certificate, in place of the one made above.
    let now = SystemTime::now();
    let expires = now + LIFE;
    let short = support::certs::client_certificate(
        pki.path(),
        &application_uri(&device, &edge()),
        now - Duration::from_secs(60),
        expires,
    );
    // Whole seconds, as in the certificate.
    let expiry_ms = TimestampMs::new(
        i64::try_from(
            expires
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_secs()
                * 1000,
        )
        .unwrap(),
    );

    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let alarms = RecordingAlarms::new();
    let log = LogId::raw(edge());
    let config = || {
        WalConfig::builder(
            dir.path(),
            log.clone(),
            LogMode::Sealing,
            Arc::new(alarms.clone()),
        )
        .build()
        .unwrap()
    };
    let wal = WalWriter::<Sealing>::open(config()).await.unwrap();
    let source = OpcUaSource::new(
        device.clone(),
        edge(),
        RunId::new(1),
        Arc::new(SystemClock::new()),
        Arc::new(alarms.clone()),
    );
    let pipeline = Pipeline::start_keeping_errors(source, wal).await;
    pipeline
        .until(LIFE, "StepUp values before the expiry", |records| {
            readings(records, step_up).count() >= 5
        })
        .await;

    // Expired, and left so for a while.
    let wait =
        Duration::from_millis(u64::try_from(expiry_ms.get() - real_now().get()).unwrap_or(0))
            + EXPIRED;
    tokio::time::sleep(wait).await;
    let errors = pipeline.errors();

    // Replaced, as an operator would; picked up without a restart.
    let replaced_at = real_now();
    let replacement =
        create_client_certificate(&device, &edge(), DEFAULT_VALIDITY_DAYS, true).unwrap();
    assert_eq!(replacement.cert, short.cert, "the same file, replaced");
    pipeline
        .until(
            BACK_WITHIN,
            "StepUp values after the replacement",
            |records| {
                readings(records, step_up)
                    .filter(|r| r.t_wall >= replaced_at)
                    .count()
                    >= 5
            },
        )
        .await;
    let back_at = pipeline
        .stored()
        .iter()
        .find_map(|r| match r {
            Record::RawPayload(r) if r.channel.id() == step_up && r.t_wall >= replaced_at => {
                Some(r.t_wall)
            }
            _ => None,
        })
        .unwrap();

    let (wal, _) = pipeline.shutdown().await;
    let head = wal.head();
    wal.close().await.unwrap();
    let reopened = WalWriter::<Sealing>::open(config()).await.unwrap();
    let envelopes = replay_all(&reopened).await;
    reopened.close().await.unwrap();
    assert_eq!(verify(&log, &envelopes).unwrap(), head);
    let records: Vec<Record> = envelopes.iter().map(|e| e.record().clone()).collect();

    // The oracle: each value once, in order, gaps exactly where values are
    // missing.
    let report = Sawtooth::counter().check(step_up, envelopes.iter().map(|e| (e.id(), e.record())));
    eprintln!("{report}");
    eprint!("{}", context(&envelopes, &report));
    report.assert_clean();

    let mut failures = Vec::new();
    // Nothing received with the expired certificate.
    let during: Vec<_> = readings(&records, step_up)
        .filter(|r| r.t_wall.get() > expiry_ms.get() + SLACK_MS && r.t_wall < replaced_at)
        .map(|r| r.t_wall)
        .collect();
    if !during.is_empty() {
        failures.push(format!(
            "{} readings between the expiry and the replacement: {during:?}",
            during.len()
        ));
    }
    // Disconnected gaps from the expiry on.
    let mut gaps: BTreeMap<String, usize> = BTreeMap::new();
    for r in &records {
        if let Record::DataGap(g) = r
            && g.channel == step_up
        {
            *gaps.entry(format!("{:?}", g.cause)).or_default() += 1;
        }
    }
    let first_gap = records.iter().find_map(|r| match r {
        Record::DataGap(g) if g.channel == step_up => Some(g.detected_at),
        _ => None,
    });
    match first_gap {
        Some(at) if (at.get() - expiry_ms.get()).abs() <= SLACK_MS => {}
        other => failures.push(format!(
            "first gap detected at {other:?}, the certificate expired at {expiry_ms:?}"
        )),
    }
    if gaps.get("Disconnected").copied().unwrap_or(0) < 2 {
        failures.push(format!(
            "expected Disconnected gaps, opening and closing: {gaps:?}"
        ));
    }
    // Reported on the stream, once.
    let reported = errors.iter().filter(|e| e.contains("expired")).count();
    if reported != 1 {
        failures.push(format!("the expiry reported {reported} times: {errors:?}"));
    }
    // One warning, then one critical alarm at the expiry; nothing else.
    let raised = alarms.alarms();
    let kinds: Vec<_> = raised
        .iter()
        .map(|a| (a.severity(), std::mem::discriminant(&a.kind)))
        .collect();
    match raised.as_slice() {
        [expiring, expired]
            if matches!(expiring.kind, AlarmKind::ClientCertificateExpiring { .. })
                && expiring.severity() == Severity::Warning
                && matches!(expired.kind, AlarmKind::ClientCertificateExpired { .. })
                && expired.severity() == Severity::Critical
                && (expired.raised_at.get() - expiry_ms.get()).abs() <= SLACK_MS => {}
        _ => failures.push(format!("alarms: {raised:?} ({kinds:?})")),
    }

    eprintln!(
        "expiry {expiry_ms:?}; first gap {first_gap:?}; replaced {replaced_at:?}; back {back_at:?} (+{} ms); gaps {gaps:?}; errors {errors:?}",
        back_at.get() - replaced_at.get()
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
