//! A connector running against `opc-plc`, its stream collected on a task,
//! for the lifecycle tests.

use std::future::poll_fn;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use selvedge_connectors::SystemClock;
use selvedge_connectors::opcua::{OpcUaDevice, OpcUaSource};
use selvedge_core::testing::RecordingAlarms;
use selvedge_core::{
    BoxFuture, ChannelId, DataGap, EdgeId, RawReading, RunId, Source, SourceEvent, TimestampMs,
};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio::time::Instant;

/// One item of the stream, as the test saw it.
#[derive(Debug, Clone)]
pub enum Seen {
    Reading(RawReading),
    Gap(DataGap),
    Error(String),
}

/// A connector for `device` on edge `edge-test`, with the system clock and
/// alarms recorded nowhere.
pub fn connector(device: OpcUaDevice) -> OpcUaSource {
    OpcUaSource::new(
        device,
        EdgeId::new("edge-test").unwrap(),
        RunId::new(1),
        Arc::new(SystemClock::new()),
        Arc::new(RecordingAlarms::new()),
    )
}

/// A running connector whose stream is collected on a task.
pub struct Running {
    seen: Arc<Mutex<Vec<Seen>>>,
    stop: Option<oneshot::Sender<()>>,
    task: JoinHandle<()>,
}

impl Running {
    /// Connects a [`connector`] for `device` and runs it.
    pub async fn start(device: OpcUaDevice) -> Self {
        Self::start_with(connector(device)).await
    }

    /// Connects `connector` and runs it.
    pub async fn start_with(mut connector: OpcUaSource) -> Self {
        super::trace::init();
        connector.connect().await.unwrap();
        let (stop, stopped) = oneshot::channel::<()>();
        let shutdown: BoxFuture<'static, ()> = Box::pin(async move {
            let _ = stopped.await;
        });
        let seen = Arc::new(Mutex::new(Vec::new()));
        let into = seen.clone();
        let task = tokio::spawn(async move {
            let mut stream = connector.run(shutdown);
            while let Some(item) = poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
                let item = match item {
                    Ok(SourceEvent::Reading(r)) => Seen::Reading(r),
                    Ok(SourceEvent::Gap(g)) => Seen::Gap(g),
                    Ok(other) => Seen::Error(format!("unexpected event {other:?}")),
                    Err(e) => Seen::Error(format!("{e:?}")),
                };
                into.lock().unwrap().push(item);
            }
        });
        Self {
            seen,
            stop: Some(stop),
            task,
        }
    }

    /// Everything seen so far.
    pub fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }

    /// Waits until `done` holds for what was seen, or panics after `limit`.
    pub async fn until(&self, limit: Duration, what: &str, done: impl Fn(&[Seen]) -> bool) {
        let deadline = Instant::now() + limit;
        while !done(&self.seen()) {
            assert!(
                Instant::now() < deadline,
                "{what}: not within {limit:?}; seen:\n{}",
                summary(&self.seen())
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// Shuts down and waits for the stream to end; returns everything.
    pub async fn shutdown(mut self) -> Vec<Seen> {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        tokio::time::timeout(Duration::from_secs(20), &mut self.task)
            .await
            .expect("the stream ends after shutdown")
            .unwrap();
        self.seen()
    }
}

/// The readings of `channel`, in stream order.
pub fn readings(seen: &[Seen], channel: ChannelId) -> Vec<&RawReading> {
    seen.iter()
        .filter_map(|s| match s {
            Seen::Reading(r) if r.channel.id() == channel => Some(r),
            _ => None,
        })
        .collect()
}

/// One line per item, for failure messages.
pub fn summary(seen: &[Seen]) -> String {
    seen.iter()
        .map(|s| match s {
            Seen::Reading(r) => format!(
                "R {} wall={} origin={:?}",
                r.channel.address.as_str().rsplit('=').next().unwrap_or(""),
                r.t_wall.get(),
                r.t_origin.map(TimestampMs::get)
            ),
            Seen::Gap(g) => format!(
                "G {:?} {}..{}",
                g.cause,
                g.last_seen.get(),
                g.detected_at.get()
            ),
            Seen::Error(e) => format!("E {e}"),
        })
        .collect::<Vec<_>>()
        .join("\n")
}
