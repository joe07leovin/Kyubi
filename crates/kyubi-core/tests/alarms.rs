//! Alarms through the public API: severities, the log an alarm names, and how repeats collapse
//! (ADR 0004).
#![allow(clippy::unwrap_used, missing_docs)]
use kyubi_core::{
    Alarm, AlarmKind, AlarmSite, ChainFault, ChannelAddress, Collapser, Delivery, DeviceId, EdgeId,
    Hash32, LogId, RecordRef, SeqId, Severity, TimestampMs,
};
use std::time::Duration;


fn log() -> LogId {
    LogId::raw(EdgeId::new("pbg-salts-edge01").unwrap())
}

fn fork_at(seq: u64, at: i64) -> Alarm {
    Alarm {
        kind: AlarmKind::Fork {
            stored: Hash32::from_bytes([1; 32]),
            received: Hash32::from_bytes([2; 32]),
        },
        location: AlarmSite::Record(RecordRef {
            log: log(),
            seq: SeqId::new(seq).unwrap(),
        }),
        raised_at: TimestampMs::new(at),
    }
}

fn torn_at(offset: u64, at: i64) -> Alarm {
    Alarm {
        kind: AlarmKind::TornTailQuarantined {
            bytes: 10,
            file: "q.torn".into(),
        },
        location: AlarmSite::Bytes {
            log: log(),
            segment: SeqId::FIRST,
            offset,
        },
        raised_at: TimestampMs::new(at),
    }
}

fn cert_rejected(device: &str, at: i64) -> Alarm {
    Alarm {
        kind: AlarmKind::ServerCertificateRejected {
            thumbprint: "a1b2".into(),
            file: "pki/rejected/server.der".into(),
        },
        location: AlarmSite::Device {
            log: log(),
            device: DeviceId::new(device).unwrap(),
        },
        raised_at: TimestampMs::new(at),
    }
}

fn t(ms: i64) -> TimestampMs {
    TimestampMs::new(ms)
}

#[test]
fn severities_are_fixed() {
    assert_eq!(fork_at(1, 0).severity(), Severity::Critical);
    assert_eq!(torn_at(0, 0).severity(), Severity::Warning);
    let broken = AlarmKind::ChainBroken {
        fault: ChainFault::SeqOverflow { last: SeqId::FIRST },
    };
    assert_eq!(broken.severity(), Severity::Critical);
    let corrupt = AlarmKind::Corruption {
        reason: "bad crc".into(),
    };
    assert_eq!(corrupt.severity(), Severity::Critical);
    let lost = AlarmKind::AcknowledgedDataLost {
        acknowledged: SeqId::new(9).unwrap(),
        recovered: Some(SeqId::new(7).unwrap()),
    };
    assert_eq!(lost.severity(), Severity::Critical);
    let durability = AlarmKind::DurabilityLost {
        reason: "sync failed".into(),
    };
    assert_eq!(durability.severity(), Severity::Critical);
    let failed = AlarmKind::DeviceFailed {
        reason: "missing client certificate".into(),
    };
    assert_eq!(failed.severity(), Severity::Critical);
    assert_eq!(cert_rejected("plc-1", 0).severity(), Severity::Critical);
    let encode = AlarmKind::EncodeFailure {
        channel: ChannelAddress::new("nsu=urn:plc;s=Level").unwrap(),
        reason: "array too long".into(),
    };
    assert_eq!(encode.severity(), Severity::Warning);
    assert!(Severity::Warning < Severity::Critical);
}

#[test]
fn alarm_names_its_log() {
    assert_eq!(fork_at(1, 0).log(), &log());
    assert_eq!(torn_at(0, 0).log(), &log());
    assert_eq!(cert_rejected("plc-1", 0).log(), &log());
}

#[test]
fn device_alarms_collapse_per_device() {
    let mut c = Collapser::new(Duration::from_secs(60));
    assert_eq!(c.offer(cert_rejected("plc-1", 0), t(0)).len(), 1);
    assert!(c.offer(cert_rejected("plc-1", 500), t(500)).is_empty());
    assert_eq!(
        c.offer(cert_rejected("plc-2", 600), t(600)).len(),
        1,
        "another device is another place"
    );
}

#[test]
fn first_occurrence_is_delivered_at_once() {
    let mut c = Collapser::new(Duration::from_secs(60));
    assert_eq!(
        c.offer(fork_at(1, 0), t(0)),
        vec![Delivery {
            alarm: fork_at(1, 0),
            repeats: 0
        }]
    );
}

#[test]
fn repeats_within_window_are_suppressed_then_summarised_on_tick() {
    let mut c = Collapser::new(Duration::from_secs(60));
    c.offer(fork_at(1, 0), t(0));
    assert!(c.offer(fork_at(1, 10_000), t(10_000)).is_empty());
    assert!(c.offer(fork_at(1, 20_000), t(20_000)).is_empty());
    assert!(c.tick(t(59_999)).is_empty(), "window still open");
    assert_eq!(
        c.tick(t(60_000)),
        vec![Delivery {
            alarm: fork_at(1, 20_000),
            repeats: 2
        }]
    );
    assert!(c.tick(t(120_000)).is_empty(), "summary is delivered once");
}

#[test]
fn repeat_after_window_delivers_summary_and_new_occurrence() {
    let mut c = Collapser::new(Duration::from_secs(60));
    c.offer(fork_at(1, 0), t(0));
    c.offer(fork_at(1, 5_000), t(5_000));
    let out = c.offer(fork_at(1, 70_000), t(70_000));
    assert_eq!(
        out,
        vec![
            Delivery {
                alarm: fork_at(1, 5_000),
                repeats: 1
            },
            Delivery {
                alarm: fork_at(1, 70_000),
                repeats: 0
            },
        ]
    );
}

#[test]
fn window_with_no_repeats_closes_silently() {
    let mut c = Collapser::new(Duration::from_secs(60));
    c.offer(fork_at(1, 0), t(0));
    assert!(c.tick(t(60_000)).is_empty());
    assert_eq!(c.offer(fork_at(1, 61_000), t(61_000)).len(), 1);
}

#[test]
fn different_places_and_kinds_are_not_collapsed() {
    let mut c = Collapser::new(Duration::from_secs(60));
    assert_eq!(c.offer(fork_at(1, 0), t(0)).len(), 1);
    assert_eq!(c.offer(fork_at(2, 0), t(0)).len(), 1, "other record");
    assert_eq!(c.offer(torn_at(0, 0), t(0)).len(), 1, "other kind");
    assert_eq!(c.offer(torn_at(8, 0), t(0)).len(), 1, "other offset");
    let mut other_log = fork_at(1, 0);
    other_log.location = AlarmSite::Record(RecordRef {
        log: LogId::derived(log().edge),
        seq: SeqId::FIRST,
    });
    assert_eq!(c.offer(other_log, t(0)).len(), 1, "other log");
}

#[test]
fn clock_going_backwards_ends_the_window() {
    let mut c = Collapser::new(Duration::from_secs(60));
    c.offer(fork_at(1, 100_000), t(100_000));
    assert_eq!(c.offer(fork_at(1, 50_000), t(50_000)).len(), 1);
}

#[test]
fn zero_window_never_collapses() {
    let mut c = Collapser::new(Duration::ZERO);
    assert_eq!(c.offer(fork_at(1, 0), t(0)).len(), 1);
    assert_eq!(c.offer(fork_at(1, 0), t(0)).len(), 1);
}
