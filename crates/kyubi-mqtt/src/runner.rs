//! One face's life in `kyubi run` (ADR 0018, M6 step 8).
//!
//! Each face (JSON, Sparkplug) runs alone in its own task over its own
//! connection and only reads the log, so it never blocks the other face or
//! ingest. On shutdown each face drains up to the log head, then publishes
//! its offline message (JSON: retained `_status` offline; Sparkplug: NDEATH
//! with the session's bdSeq), waits for its `PUBACK` and disconnects. Every
//! phase is bounded by `shutdown_timeout`: a hung broker is logged and the
//! face exits.
//!
//! JSON start, when the mapping bundle changed since the last birth:
//! connect, clear the vacated topics (empty retained, both trees) and wait
//! for their `PUBACK`s, then birth, then call `on_born` (the caller records
//! the new mapping version). If the clears are not all acknowledged,
//! `on_born` is not called, so the next start clears again.

use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::KokonoeTransport;
use kyubi_core::{LogReplay, SeqId};
use tokio::time::{sleep, timeout};

use crate::publisher::{KokonoeEncoder, KokonoePublisher};
use crate::sparkplug::SparkplugPublisher;

/// How long each phase may take.
#[derive(Debug, Clone, Copy)]
pub struct FaceTiming {
    /// Wait between failed connects (JSON; Sparkplug paces itself).
    pub retry: Duration,
    /// Wait for the start-up clears to be acknowledged.
    pub clear_timeout: Duration,
    /// Bound on the drain, and on the offline publish and disconnect.
    pub shutdown_timeout: Duration,
}

/// How a face ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FaceReport {
    /// Whether it ever connected.
    pub connected: bool,
    /// Whether its position reached the log head on shutdown.
    pub drained: bool,
    /// Whether its offline message was acknowledged.
    pub offline_acked: bool,
    /// Its persisted position at the end.
    pub position: Option<SeqId>,
}

/// What the JSON face does at start.
#[derive(Default)]
pub struct JsonStart {
    /// Shared sizes of the last completed JSON projection turn. Available
    /// even before connection succeeds or if shutdown interrupts a turn.
    pub sizes: Option<Arc<StateSizes>>,
    /// Topics to clear before the first birth (rename clears).
    pub clears: Vec<String>,
    /// Called once, after the first birth, if every clear was acknowledged.
    pub on_born: Option<Box<dyn FnOnce() + Send>>,
}

/// Coherent snapshot of JSON view and unresolved gap-table cardinalities.
#[derive(Debug, Default)]
pub struct StateSizes(Mutex<(usize, usize)>);

impl StateSizes {
    /// Latest observed sizes; zero before the first projection turn.
    pub fn snapshot(&self) -> (usize, usize) {
        *self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn record(&self, view: usize, gaps: usize) {
        *self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = (view, gaps);
    }
}

struct SizesOnDrop(Arc<StateSizes>);

impl Drop for SizesOnDrop {
    fn drop(&mut self) {
        let (view_entries, gap_entries) = self.0.snapshot();
        tracing::info!(view_entries, gap_entries, "kokonoe json state sizes");
    }
}

/// Runs the JSON face until `shutdown`, then drains and goes offline.
pub async fn run_json_face<T, E, L>(
    mut publisher: KokonoePublisher<T, E>,
    mut log: L,
    start: JsonStart,
    shutdown: impl Future<Output = ()> + Send,
    timing: FaceTiming,
) -> FaceReport
where
    T: KokonoeTransport,
    E: KokonoeEncoder,
    L: LogReplay,
{
    let sizes = start.sizes.clone().unwrap_or_default();
    let _sizes_on_exit = SizesOnDrop(sizes.clone());
    sizes.record(publisher.view().len(), publisher.gap_entries());
    tokio::pin!(shutdown);
    let mut report = FaceReport {
        connected: false,
        drained: false,
        offline_acked: false,
        position: publisher.persisted(),
    };
    loop {
        tokio::select! {
            () = &mut shutdown => return report,
            r = publisher.transport_mut().connect() => match r {
                Ok(()) => break,
                Err(err) => tracing::warn!(error = %err, "kokonoe json connect failed; retrying"),
            },
        }
        tokio::select! {
            () = &mut shutdown => return report,
            () = sleep(timing.retry) => {}
        }
    }
    report.connected = true;
    let mut on_born = start.on_born;
    let mut stopping = false;
    if !start.clears.is_empty() {
        tokio::select! {
            () = &mut shutdown => stopping = true,
            ok = publisher.clear(&start.clears, timing.clear_timeout) => if !ok {
                tracing::warn!(
                    topics = start.clears.len(),
                    "kokonoe clears not all acknowledged; stale retained topics may remain until the next start clears them"
                );
                on_born = None;
            },
        }
    }
    while !stopping {
        tokio::select! {
            () = &mut shutdown => stopping = true,
            () = publisher.turn(&mut log) => {}
        }
        sizes.record(publisher.view().len(), publisher.gap_entries());
        if publisher.born()
            && let Some(f) = on_born.take()
        {
            f();
        }
    }
    let t = timing.shutdown_timeout;
    report.drained = timeout(t, publisher.drain(&mut log, t))
        .await
        .unwrap_or(false);
    if !report.drained {
        tracing::warn!("kokonoe json did not drain to the head before the shutdown timeout");
    }
    report.offline_acked = timeout(t * 2, publisher.go_offline(t))
        .await
        .unwrap_or(false);
    report.position = publisher.persisted();
    sizes.record(publisher.view().len(), publisher.gap_entries());
    report
}

/// Runs the Sparkplug face until `shutdown`, then drains and publishes
/// NDEATH.
pub async fn run_sparkplug_face<T, L>(
    mut publisher: SparkplugPublisher<T>,
    mut log: L,
    shutdown: impl Future<Output = ()> + Send,
    timing: FaceTiming,
) -> FaceReport
where
    T: KokonoeTransport,
    L: LogReplay,
{
    tokio::pin!(shutdown);
    let mut connected = false;
    loop {
        tokio::select! {
            () = &mut shutdown => break,
            () = publisher.turn(&mut log) => {}
        }
        connected |= publisher.current_bd_seq().is_some();
    }
    let t = timing.shutdown_timeout;
    let drained = timeout(t, publisher.drain(&mut log, t))
        .await
        .unwrap_or(false);
    if connected && !drained {
        tracing::warn!("kokonoe sparkplug did not drain to the head before the shutdown timeout");
    }
    let offline_acked = timeout(t * 2, publisher.go_offline(t))
        .await
        .unwrap_or(false);
    FaceReport {
        connected,
        drained,
        offline_acked,
        position: publisher.persisted(),
    }
}
