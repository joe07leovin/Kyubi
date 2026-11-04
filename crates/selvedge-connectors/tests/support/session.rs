//! Connecting a [`ReadOnlySession`] in a test: polls its events on a task
//! and waits until it is connected.

use std::future::poll_fn;
use std::pin::Pin;
use std::time::Duration;

use futures_core::Stream;
use opcua::client::{SessionConnectMode, SessionPollResult};
use selvedge_connectors::opcua::{OpcUaDevice, ReadOnlySession};
use selvedge_core::EdgeId;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

/// How long connecting and closing may take.
pub const TIMEOUT: Duration = Duration::from_secs(30);

/// A connected session and the task polling its events.
pub struct Connected {
    /// The session.
    pub session: ReadOnlySession,
    /// How it connected.
    pub mode: SessionConnectMode,
    /// Ends when the session's events end.
    events: JoinHandle<()>,
}

impl Connected {
    /// Connects `device` and waits for the session; panics with `context`
    /// (such as the server's log) if that takes longer than [`TIMEOUT`].
    pub async fn new(device: &OpcUaDevice, context: impl Fn() -> String) -> Self {
        super::trace::init();
        let edge = EdgeId::new("edge-test").unwrap();
        let (session, mut events) = ReadOnlySession::connect(device, &edge).await.unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let events = tokio::spawn(async move {
            while let Some(event) = poll_fn(|cx| Pin::new(&mut events).poll_next(cx)).await {
                let _ = tx.send(event);
            }
        });
        let mode = tokio::time::timeout(TIMEOUT, async {
            while let Some(event) = rx.recv().await {
                if let Ok(SessionPollResult::Reconnected(mode)) = event {
                    return mode;
                }
            }
            panic!("the session events ended before connecting");
        })
        .await
        .unwrap_or_else(|_| panic!("not connected within {TIMEOUT:?}; {}", context()));
        Self {
            session,
            mode,
            events,
        }
    }

    /// Closes the session and waits for its events to end.
    pub async fn close(self) {
        self.session.close().await.unwrap();
        tokio::time::timeout(TIMEOUT, self.events)
            .await
            .expect("the session events end after close")
            .unwrap();
    }
}
