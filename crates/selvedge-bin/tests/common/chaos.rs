//! Shared by the chaos tests (ADR 0013): the seed, and what a replayed log
//! says about each outage.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rand::SeedableRng;
use rand::rngs::StdRng;
use selvedge_core::testing::sawtooth::{SawtoothReport, ViolationKind};
use selvedge_core::{ChannelId, Envelope, GapCause, RawReading, Record, SeqId, TimestampMs};

use crate::support::proxy::WireValue;

/// `CHAOS_SEED` if set, else one from the clock; printed either way, with
/// the number of cycles (`CHAOS_CYCLES`, at least 1, else `default_cycles`).
pub fn seeded(default_cycles: u64) -> (u64, u64, StdRng) {
    let seed = env_u64("CHAOS_SEED").unwrap_or_else(|| {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        u64::try_from(nanos.as_nanos() % u128::from(u64::MAX)).unwrap()
    });
    let cycles = env_u64("CHAOS_CYCLES").unwrap_or(default_cycles).max(1);
    eprintln!("CHAOS_SEED={seed} CHAOS_CYCLES={cycles}");
    (seed, cycles, StdRng::seed_from_u64(seed))
}

fn env_u64(name: &str) -> Option<u64> {
    std::env::var(name).ok().and_then(|v| v.parse().ok())
}

/// The channel's readings among `records`.
pub fn readings(records: &[Record], channel: ChannelId) -> impl Iterator<Item = &RawReading> {
    records.iter().filter_map(move |r| match r {
        Record::RawPayload(reading) if reading.channel.id() == channel => Some(reading),
        _ => None,
    })
}

/// A `u32be` reading's value.
pub fn value(reading: &RawReading) -> i128 {
    i128::from(u32::from_be_bytes(
        reading.payload.as_bytes().try_into().unwrap(),
    ))
}

/// The records around each violation, three either side, with receive
/// and server times: enough to tell a value the server never sent from
/// one lost on the way.
pub fn context(envelopes: &[Envelope], report: &SawtoothReport) -> String {
    let mut out = String::new();
    for v in &report.violations {
        let Some(at) = envelopes.iter().position(|e| e.id() == v.at) else {
            continue;
        };
        out.push_str(&format!("around {v}:\n"));
        for e in &envelopes[at.saturating_sub(3)..(at + 4).min(envelopes.len())] {
            let line = match e.record() {
                Record::RawPayload(r) => format!(
                    "value {} t_wall {} t_origin {:?} quality {:?}",
                    match <[u8; 4]>::try_from(r.payload.as_bytes()) {
                        Ok(b) => u32::from_be_bytes(b).to_string(),
                        Err(_) => format!("none ({:?} {:?})", r.channel.encoding, r.payload),
                    },
                    r.t_wall.get(),
                    r.t_origin.map(TimestampMs::get),
                    r.source_quality,
                ),
                Record::DataGap(g) => format!(
                    "gap {:?} {}..{}",
                    g.cause,
                    g.last_seen.get(),
                    g.detected_at.get()
                ),
                other => format!("{other:?}"),
            };
            out.push_str(&format!("  {:>6} {line}\n", e.id().get()));
        }
    }
    out
}

/// Each violation of a sawtooth report, judged
/// against the values the proxy saw on the wire.
pub struct Judged {
    /// Missing values the server never sent: its skips.
    pub server_skips: Vec<String>,
    /// Missing values that were on the wire but are not in the log.
    pub lost_by_us: Vec<String>,
    /// Violations the wire cannot settle (not a jump).
    pub unexplained: Vec<String>,
}

impl Judged {
    /// Fails unless every violation is a skip the server made.
    #[track_caller]
    pub fn assert_none_lost_or_unexplained(&self) {
        assert!(
            self.lost_by_us.is_empty() && self.unexplained.is_empty(),
            "{self}"
        );
    }
}

impl std::fmt::Display for Judged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(
            f,
            "against the wire: {} server skips, {} on the wire but not in the log, {} unexplained",
            self.server_skips.len(),
            self.lost_by_us.len(),
            self.unexplained.len()
        )?;
        for line in self
            .server_skips
            .iter()
            .chain(&self.lost_by_us)
            .chain(&self.unexplained)
        {
            writeln!(f, "  {line}")?;
        }
        Ok(())
    }
}

/// Judges every violation in `report` against `wire`
/// (one channel's values, in the order the proxy forwarded them): were the
/// missing values ever sent? A jump's window runs from 2 s before its
/// earlier value to its later one, by receive time (the proxy reads a
/// value before the client does).
pub fn against_wire(envelopes: &[Envelope], wire: &[WireValue], report: &SawtoothReport) -> Judged {
    let mut judged = Judged {
        server_skips: Vec::new(),
        lost_by_us: Vec::new(),
        unexplained: Vec::new(),
    };
    let t_wall = |seq: SeqId| {
        envelopes
            .iter()
            .find(|e| e.id() == seq)
            .and_then(|e| match e.record() {
                Record::RawPayload(r) => Some(r.t_wall.get()),
                _ => None,
            })
    };
    for v in &report.violations {
        let ViolationKind::UncoveredJump {
            from, to, previous, ..
        } = v.kind
        else {
            judged.unexplained.push(v.to_string());
            continue;
        };
        let (Some(start), Some(end)) = (t_wall(previous), t_wall(v.at)) else {
            judged.unexplained.push(v.to_string());
            continue;
        };
        let window: Vec<&WireValue> = wire
            .iter()
            .filter(|w| (start - 2_000..=end).contains(&w.received_ms))
            .collect();
        let missing: Vec<u32> = ((from + 1)..to)
            .filter_map(|m| u32::try_from(m).ok())
            .collect();
        let sent: Vec<u32> = missing
            .iter()
            .copied()
            .filter(|m| window.iter().any(|w| w.as_u32() == Some(*m)))
            .collect();
        // The wire either side of the jump: the server's values and their
        // source times.
        let near: Vec<String> = window
            .iter()
            .filter(|w| {
                w.as_u32()
                    .is_some_and(|x| (from - 2..=to + 2).contains(&i128::from(x)))
            })
            .map(|w| format!("{:?} src {:?}", w.as_u32(), w.source_ms))
            .collect();
        if sent.is_empty() {
            judged.server_skips.push(format!(
                "{v}: never on the wire, the server skipped {missing:?}; wire: {}",
                near.join(", ")
            ));
        } else {
            judged.lost_by_us.push(format!(
                "{v}: ON THE WIRE, NOT IN THE LOG: {sent:?}; wire: {}",
                near.join(", ")
            ));
        }
    }
    judged
}

/// Whether `v`, missing from the log, falls between two consecutive
/// readings with a gap of the channel between them. For a counter that
/// only rises in the run (no restarts), so that its readings are in value
/// order.
pub fn covered_by_gap(records: &[Record], channel: ChannelId, v: i128) -> bool {
    let mut before: Option<i128> = None;
    let mut gap_since = false;
    for r in records {
        match r {
            Record::DataGap(g) if g.channel == channel => gap_since = true,
            Record::RawPayload(reading) if reading.channel.id() == channel => {
                let now = value(reading);
                if before.is_some_and(|b| b < v) && v < now {
                    return gap_since;
                }
                before = Some(now);
                gap_since = false;
            }
            _ => {}
        }
    }
    false
}

/// Whether the channel's log ends with a gap after its last reading: the
/// closing gap that covers whatever came after it (at shutdown, Downtime;
/// stopping while down, Disconnected).
pub fn closed_after_last(records: &[Record], channel: ChannelId) -> bool {
    records
        .iter()
        .rev()
        .find_map(|r| match r {
            Record::DataGap(g) if g.channel == channel => Some(true),
            Record::RawPayload(reading) if reading.channel.id() == channel => Some(false),
            _ => None,
        })
        .unwrap_or(false)
}

/// What the log shows of the outage that began at `from`.
#[derive(Debug, Clone, Copy)]
pub struct Outage {
    /// From `from` to the first gap detected after it.
    pub detect: Duration,
    /// The value before the first gap, and the first after it.
    pub before: i128,
    /// The first value after the gap.
    pub after: i128,
}

impl Outage {
    /// The values missing, or `None` after a reset (the counter restarted).
    pub fn missed(&self) -> Option<i128> {
        (self.after > self.before).then(|| self.after - self.before - 1)
    }

    /// `missed` as text: a count, or the reset.
    pub fn missed_text(&self) -> String {
        match self.missed() {
            Some(n) => n.to_string(),
            None => format!("reset {} -> {}", self.before, self.after),
        }
    }
}

/// The outage that began at `from`: its first gap of `causes` detected at
/// or after `from` (a refused connection is often a gap in the same
/// millisecond), and the channel's values around it.
pub fn outage(
    records: &[Record],
    channel: ChannelId,
    from: TimestampMs,
    causes: &[GapCause],
) -> Outage {
    let first_gap = records
        .iter()
        .position(|r| {
            matches!(r, Record::DataGap(g) if g.channel == channel
                && causes.contains(&g.cause)
                && g.detected_at >= from)
        })
        .unwrap_or_else(|| panic!("no gap of {causes:?} detected after {from:?}"));
    let Record::DataGap(gap) = &records[first_gap] else {
        unreachable!("found as a gap");
    };
    let detect = Duration::from_millis(
        u64::try_from(gap.detected_at.get() - from.get()).unwrap_or_default(),
    );
    let before = readings(&records[..first_gap], channel)
        .last()
        .map(value)
        .expect("a reading before the outage");
    let after = readings(&records[first_gap..], channel)
        .next()
        .map(value)
        .expect("a reading after the outage");
    Outage {
        detect,
        before,
        after,
    }
}
