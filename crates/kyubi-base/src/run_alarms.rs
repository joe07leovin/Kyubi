//! The one alarm adapter of `kyubi run`: a bounded hand-off from whoever raises an alarm to a
//! task that collapses repeats (core's `Collapser`) and prints what is left to the log output.
//!
//! `raise` never blocks and never fails (ADR 0004): when the hand-off is full the alarm is counted
//! as dropped, and the count is in the status line.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use kyubi_core::{Alarm, AlarmSink, Collapser, Delivery, Severity, TimestampMs};
use tokio::sync::mpsc;

/// What the status line says about alarms.
#[derive(Debug, Clone, Default)]
pub struct AlarmCounts {
    raised: Arc<AtomicU64>,
    dropped: Arc<AtomicU64>,
}

impl AlarmCounts {
    /// Alarms raised so far (before collapsing).
    pub fn raised(&self) -> u64 {
        self.raised.load(Ordering::Relaxed)
    }

    /// Alarms lost because the hand-off was full.
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

/// The sink given to every adapter.
#[derive(Debug)]
pub struct HandOff {
    tx: mpsc::Sender<Alarm>,
    counts: AlarmCounts,
}

impl HandOff {
    /// A sink with room for `capacity` alarms, the receiving end, and the counters.
    pub fn new(capacity: usize) -> (Arc<Self>, mpsc::Receiver<Alarm>, AlarmCounts) {
        let (tx, rx) = mpsc::channel(capacity);
        let counts = AlarmCounts::default();
        let sink = Arc::new(Self {
            tx,
            counts: counts.clone(),
        });
        (sink, rx, counts)
    }
}

impl AlarmSink for HandOff {
    fn raise(&self, alarm: Alarm) {
        self.counts.raised.fetch_add(1, Ordering::Relaxed);
        if self.tx.try_send(alarm).is_err() {
            self.counts.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// Starts the alarm adapter: the sink, its counters, and the task that prints. The task ends, after
/// printing everything handed over and every pending summary, once `finish` is sent to.
pub(crate) fn start_with_policy(
    clock: crate::engine_ports::Clock,
    policy: kyubi_adapter_contract::configuration::RuntimePolicy,
) -> (
    Arc<HandOff>,
    AlarmCounts,
    tokio::sync::oneshot::Sender<()>,
    tokio::task::JoinHandle<()>,
) {
    let (sink, rx, counts) = HandOff::new(policy.alarm_queue.get());
    let (finish, finished) = tokio::sync::oneshot::channel();
    let task = tokio::spawn(drain(
        rx,
        Collapser::new(Duration::from_millis(policy.alarm_collapse_ms.get())),
        clock,
        print,
        finished,
        Duration::from_millis(policy.alarm_tick_ms.get()),
        Duration::from_millis(policy.alarm_collapse_ms.get()),
    ));
    (sink, counts, finish, task)
}

/// Collapses and prints alarms until `finished`, then flushes.
async fn drain(
    mut rx: mpsc::Receiver<Alarm>,
    mut collapser: Collapser,
    clock: crate::engine_ports::Clock,
    mut emit: impl FnMut(&Delivery),
    mut finished: tokio::sync::oneshot::Receiver<()>,
    tick_every: Duration,
    collapse_window: Duration,
) {
    let mut tick = tokio::time::interval(tick_every);
    loop {
        tokio::select! {
            received = rx.recv() => match received {
                Some(alarm) => collapser.offer(alarm, clock.now()).iter().for_each(&mut emit),
                None => break,
            },
            _ = tick.tick() => collapser.tick(clock.now()).iter().for_each(&mut emit),
            _ = &mut finished => break,
        }
    }
    while let Ok(alarm) = rx.try_recv() {
        collapser
            .offer(alarm, clock.now())
            .iter()
            .for_each(&mut emit);
    }
    let window = i64::try_from(collapse_window.as_millis()).unwrap_or(i64::MAX);
    let after = TimestampMs::new(clock.now().get().saturating_add(window));
    collapser.tick(after).iter().for_each(&mut emit);
}

/// Prints one delivery to the log output: critical as an error, the rest as a warning.
fn print(delivery: &Delivery) {
    let text = describe(delivery);
    match delivery.alarm.severity() {
        Severity::Critical => tracing::error!("{text}"),
        Severity::Warning => tracing::warn!("{text}"),
    }
}

/// One line for an alarm: what, where, and how many repeats it stands for.
fn describe(delivery: &Delivery) -> String {
    let alarm = &delivery.alarm;
    let repeats = match delivery.repeats {
        0 => String::new(),
        n => format!(" (and {n} more like it since the last)"),
    };
    format!(
        "ALARM {:?}: {:?} at {:?}{repeats}",
        alarm.severity(),
        alarm.kind,
        alarm.location
    )
}

#[cfg(test)]
mod tests {
    use kyubi_core::{AlarmKind, AlarmSite, DeviceId, EdgeId, LogId};

    use super::*;

    fn alarm(at: i64) -> Alarm {
        Alarm {
            kind: AlarmKind::EncodeFailure {
                channel: kyubi_core::ChannelAddress::new("nsu=urn:x;s=A").unwrap(),
                reason: "x".to_owned(),
            },
            location: AlarmSite::Device {
                log: LogId::raw(EdgeId::new("e").unwrap()),
                device: DeviceId::new("plc").unwrap(),
            },
            raised_at: TimestampMs::new(at),
        }
    }

    #[test]
    fn a_full_hand_off_drops_and_counts_and_never_blocks() {
        let (sink, _rx, counts) = HandOff::new(2);
        for n in 0..5 {
            sink.raise(alarm(n));
        }
        assert_eq!((counts.raised(), counts.dropped()), (5, 3));
    }

    #[tokio::test]
    async fn repeats_are_collapsed_and_flushed_at_the_end() {
        #[derive(Debug)]
        struct Fixed;
        impl crate::engine_ports::WallClock for Fixed {
            fn now(&self) -> TimestampMs {
                TimestampMs::new(1_000)
            }
        }
        let clock: crate::engine_ports::Clock = std::sync::Arc::new(Fixed);
        let (sink, rx, _counts) = HandOff::new(16);
        for n in 0..4 {
            sink.raise(alarm(n));
        }
        let (finish, finished) = tokio::sync::oneshot::channel();
        let printed = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let into = printed.clone();
        let task = tokio::spawn(drain(
            rx,
            Collapser::new(Duration::from_millis(
                crate::settings::bootstrap().runtime.alarm_collapse_ms.get(),
            )),
            clock,
            move |d| into.lock().unwrap().push(d.repeats),
            finished,
            Duration::from_millis(crate::settings::bootstrap().runtime.alarm_tick_ms.get()),
            Duration::from_millis(crate::settings::bootstrap().runtime.alarm_collapse_ms.get()),
        ));
        tokio::time::sleep(Duration::from_millis(50)).await;
        let _ = finish.send(());
        task.await.unwrap();
        assert_eq!(*printed.lock().unwrap(), vec![0, 3]);
    }
}
