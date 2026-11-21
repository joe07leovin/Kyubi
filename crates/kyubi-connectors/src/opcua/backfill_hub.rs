//! What the source's driver shares with the backfill task of its device
//! (ADR 0015): a handle to read history through, the nodes, the history
//! support per channel, and a signal after every (re)subscribe.
//!
//! The driver publishes after each subscribe, once history support is
//! detected, and withdraws the handle when the connection is lost; the
//! backfill task takes its jobs from the log, not from here.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use kyubi_core::ChannelId;
use kyubi_history_contract::HistorySupport;
use opcua::sync::RwLock;
use opcua::types::ContextOwned;
use tokio::sync::watch;

use super::backfill::{BackfillChannel, HistoryReader, HistorySupportLookup};
use super::history::{HistoryError, RawHistory, RawHistoryQuery};
use super::session::HistoryHandle;

#[derive(Default)]
struct State {
    handle: Option<HistoryHandle>,
    context: Option<Arc<RwLock<ContextOwned>>>,
    channels: Vec<BackfillChannel>,
    support: HashMap<ChannelId, HistorySupport>,
}

/// Shared between one source's driver and its backfill task. Clone the `Arc`.
pub struct BackfillHub {
    state: Mutex<State>,
    published: watch::Sender<u64>,
}

impl std::fmt::Debug for BackfillHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BackfillHub").finish_non_exhaustive()
    }
}

impl BackfillHub {
    /// An empty hub: nothing published yet.
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State::default()),
            published: watch::channel(0).0,
        })
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Fires after every publish; the value counts them.
    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.published.subscribe()
    }

    /// True while a session can be read from.
    pub fn connected(&self) -> bool {
        self.state().handle.is_some()
    }

    /// The channels of the last publish, with their nodes.
    pub fn channels(&self) -> Vec<BackfillChannel> {
        self.state().channels.clone()
    }

    /// The encoding context of the last published session.
    pub fn context(&self) -> Option<Arc<RwLock<ContextOwned>>> {
        self.state().context.clone()
    }

    pub(super) fn publish(
        &self,
        handle: HistoryHandle,
        context: Arc<RwLock<ContextOwned>>,
        channels: Vec<BackfillChannel>,
        support: HashMap<ChannelId, HistorySupport>,
    ) {
        {
            let mut state = self.state();
            state.handle = Some(handle);
            state.context = Some(context);
            state.channels = channels;
            state.support = support;
        }
        self.published.send_modify(|n| *n += 1);
    }

    /// The connection is lost or the session replaced: reads fail at once.
    pub(super) fn withdraw(&self) {
        self.state().handle = None;
    }
}

impl HistorySupportLookup for Arc<BackfillHub> {
    fn support(&self, channel: &ChannelId) -> HistorySupport {
        self.state()
            .support
            .get(channel)
            .copied()
            .unwrap_or(HistorySupport::Unknown)
    }
}

impl HistoryReader for Arc<BackfillHub> {
    async fn read(&self, query: &RawHistoryQuery) -> Result<RawHistory, HistoryError> {
        let handle = self.state().handle.clone();
        match handle {
            Some(handle) => handle.history_read_raw(query).await,
            None => Err(HistoryError::NoSession),
        }
    }
}
