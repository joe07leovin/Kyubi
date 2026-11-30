//! Alarms: conditions that need a human (ADR 0004).
//!
//! Core defines what an alarm is, how severe it is, and how repeats collapse.
//! Delivering alarms (a bounded queue, a dropped-alarm counter, the real
//! clock) is an adapter's job; adapters raise alarms through
//! [`AlarmSink`](crate::AlarmSink).

use std::collections::HashMap;
use std::mem::{Discriminant, discriminant};
use std::time::Duration;

use crate::channel::{ChannelAddress, DeviceId};
use crate::error::ChainFault;
use crate::id::{Hash32, SeqId};
use crate::log::{LogId, RecordRef};
use crate::time::TimestampMs;

/// How urgently an alarm needs attention. Ordered: `Warning < Critical`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Severity {
    /// Something was handled automatically but should be reviewed.
    Warning,
    /// Integrity is in question; a human must act.
    Critical,
}

/// Where an alarm happened.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AlarmSite {
    /// At a specific record.
    Record(RecordRef),
    /// Below the record level: a byte offset in a storage segment.
    Bytes {
        /// The log the segment belongs to.
        log: LogId,
        /// The segment, named by the first id it holds.
        segment: SeqId,
        /// Byte offset within the segment.
        offset: u64,
    },
    /// At a source device, as a whole.
    Device {
        /// The log the device's readings go to.
        log: LogId,
        /// The device.
        device: DeviceId,
    },
    /// At a log as a whole: its storage volume.
    Log(LogId),
}

impl AlarmSite {
    /// The log the alarm concerns.
    pub fn log(&self) -> &LogId {
        match self {
            AlarmSite::Record(r) => &r.log,
            AlarmSite::Bytes { log, .. } | AlarmSite::Device { log, .. } => log,
            AlarmSite::Log(log) => log,
        }
    }
}

/// What happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AlarmKind {
    /// An imported envelope has the id of a stored one but a different hash.
    Fork {
        /// Hash already stored at that id.
        stored: Hash32,
        /// Hash received for the same id.
        received: Hash32,
    },
    /// Stored envelopes do not form a valid chain.
    ChainBroken {
        /// How the chain is broken.
        fault: ChainFault,
    },
    /// Stored bytes are damaged beyond what recovery may repair.
    Corruption {
        /// What is wrong, for the operator.
        reason: String,
    },
    /// Recovery would leave the log without a record that was acknowledged
    /// (its head stored outside the log), or with a different one.
    AcknowledgedDataLost {
        /// The acknowledged id.
        acknowledged: SeqId,
        /// The head recovery could establish, if any.
        recovered: Option<SeqId>,
    },
    /// A sync failed, so durability can no longer be trusted. The WAL stops
    /// accepting writes until it is reopened with full verification.
    DurabilityLost {
        /// What failed, for the operator.
        reason: String,
    },
    /// A torn tail was copied to quarantine and truncated on recovery.
    TornTailQuarantined {
        /// Bytes moved to quarantine.
        bytes: u64,
        /// Name of the quarantine file.
        file: String,
    },
    /// A device's server certificate is not trusted, so no secure session
    /// can be opened and the device sends no data. It may be a new
    /// certificate, or a man in the middle (ADR 0008).
    ServerCertificateRejected {
        /// The certificate's thumbprint, as the protocol shows it.
        thumbprint: String,
        /// Where the rejected certificate was stored for an operator to
        /// review and, if genuine, trust.
        file: String,
    },
    /// Kyubi's own client certificate for a device expires soon: replace
    /// it before then, or the device stops sending (ADR 0013, step 11).
    ClientCertificateExpiring {
        /// The certificate file.
        file: String,
        /// The end of its validity, RFC 3339.
        not_after: String,
    },
    /// Kyubi's own client certificate for a device has expired: the
    /// session was closed and no new one is opened until the certificate is
    /// replaced; the gaps say so meanwhile (ADR 0013, step 11).
    ClientCertificateExpired {
        /// The certificate file.
        file: String,
        /// The end of its validity, RFC 3339.
        not_after: String,
    },
    /// A device failed terminally (configuration a human must fix): its
    /// source stopped and will not retry. Other devices keep running
    /// (ADR 0016).
    DeviceFailed {
        /// What failed, for the operator.
        reason: String,
    },
    /// A destination stopped after records it never accepts, or because its
    /// set-aside store is full. It waits for a person; nothing is deleted.
    DeliveryStopped {
        /// The destination that stopped.
        destination: String,
        /// What stopped it, for the operator.
        reason: String,
    },
    /// A value from a device could not be re-encoded for storage, so it is
    /// missing from the log; an `EncodeFailure` gap records the span (ADR 0008).
    EncodeFailure {
        /// The channel the value came from.
        channel: ChannelAddress,
        /// What failed, for the operator.
        reason: String,
    },
    /// The log's disk is below its reserve: intake paused, losses counted (hole 57).
    DiskLow {
        /// Bytes available to Kyubi on the volume when measured.
        available_bytes: u64,
        /// The reserve kept free; intake resumes at it plus the resume margin.
        reserve_bytes: u64,
    },
}

impl AlarmKind {
    /// Fixed severity per kind.
    pub fn severity(&self) -> Severity {
        match self {
            AlarmKind::Fork { .. }
            | AlarmKind::ChainBroken { .. }
            | AlarmKind::Corruption { .. }
            | AlarmKind::AcknowledgedDataLost { .. }
            | AlarmKind::DurabilityLost { .. }
            | AlarmKind::DeviceFailed { .. }
            | AlarmKind::DeliveryStopped { .. }
            | AlarmKind::DiskLow { .. }
            | AlarmKind::ServerCertificateRejected { .. }
            | AlarmKind::ClientCertificateExpired { .. } => Severity::Critical,
            AlarmKind::TornTailQuarantined { .. }
            | AlarmKind::EncodeFailure { .. }
            | AlarmKind::ClientCertificateExpiring { .. } => Severity::Warning,
        }
    }
}

/// One alarm: what happened, where, and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alarm {
    /// What happened.
    pub kind: AlarmKind,
    /// Where it happened; names the log.
    pub location: AlarmSite,
    /// When it was raised.
    pub raised_at: TimestampMs,
}

impl Alarm {
    /// The log the alarm concerns.
    pub fn log(&self) -> &LogId {
        self.location.log()
    }

    /// How severe the alarm is.
    pub fn severity(&self) -> Severity {
        self.kind.severity()
    }
}

/// An alarm to deliver, with how many identical alarms it stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delivery {
    /// The alarm to deliver (the latest occurrence for a summary).
    pub alarm: Alarm,
    /// Identical alarms suppressed since the last delivery for this place.
    /// 0 for a first occurrence.
    pub repeats: u32,
}

type CollapseKey = (Discriminant<AlarmKind>, AlarmSite);

#[derive(Debug, Clone)]
struct Window {
    opened: TimestampMs,
    suppressed: u32,
    latest: Alarm,
}

/// Collapses repeats of the same alarm kind at the same location within a window.
///
/// Pure: it never reads a clock; callers pass the current time. The first
/// occurrence is delivered at once. Repeats within `window` are counted, and
/// delivered as one summary (the latest occurrence plus a count) when the
/// window has passed, either by [`Collapser::tick`] or by the next occurrence.
/// If the clock goes backwards, the window is treated as over, so alarms are
/// never suppressed for longer than intended.
#[derive(Debug, Clone)]
pub struct Collapser {
    window: Duration,
    open: HashMap<CollapseKey, Window>,
}

impl Collapser {
    /// A collapser with the given window.
    pub fn new(window: Duration) -> Self {
        Self {
            window,
            open: HashMap::new(),
        }
    }

    fn expired(&self, w: &Window, now: TimestampMs) -> bool {
        let elapsed = i128::from(now.get()) - i128::from(w.opened.get());
        elapsed < 0 || elapsed >= self.window.as_millis() as i128
    }

    /// Offers an alarm raised at `now`; returns what to deliver now.
    pub fn offer(&mut self, alarm: Alarm, now: TimestampMs) -> Vec<Delivery> {
        let key = (discriminant(&alarm.kind), alarm.location.clone());
        let mut out = Vec::new();
        if let Some(w) = self.open.get(&key) {
            if !self.expired(w, now) {
                if let Some(w) = self.open.get_mut(&key) {
                    w.suppressed = w.suppressed.saturating_add(1);
                    w.latest = alarm;
                }
                return out;
            }
            if let Some(w) = self.open.remove(&key) {
                out.extend(summary(w));
            }
        }
        self.open.insert(
            key,
            Window {
                opened: now,
                suppressed: 0,
                latest: alarm.clone(),
            },
        );
        out.push(Delivery { alarm, repeats: 0 });
        out
    }

    /// Closes windows that have passed at `now` and returns summaries of any
    /// repeats they suppressed. Call it periodically.
    pub fn tick(&mut self, now: TimestampMs) -> Vec<Delivery> {
        let expired: Vec<CollapseKey> = self
            .open
            .iter()
            .filter(|(_, w)| self.expired(w, now))
            .map(|(k, _)| k.clone())
            .collect();
        let mut out: Vec<Delivery> = expired
            .into_iter()
            .filter_map(|k| self.open.remove(&k))
            .filter_map(summary)
            .collect();
        out.sort_by_key(|d| d.alarm.raised_at);
        out
    }
}

fn summary(w: Window) -> Option<Delivery> {
    (w.suppressed > 0).then_some(Delivery {
        alarm: w.latest,
        repeats: w.suppressed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::log::EdgeId;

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
}
