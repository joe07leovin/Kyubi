//! Shared sync-before-receipt and fail-closed replay/append mechanics.
use crate::CoordinatorError;
use kyubi_core::{ChainHead, Envelope, LogId, LogStore, Record, SeqId, verify, verify_from};
use std::future::poll_fn;

pub(crate) trait Projection {
    fn head(&self) -> Option<ChainHead>;
    fn apply(&mut self, envelope: &Envelope) -> Result<(), CoordinatorError>;
}
pub(crate) struct Journal<L: LogStore, P: Projection> {
    store: L,
    pub(crate) state: P,
    stopped: bool,
}
impl<L: LogStore, P: Projection> Journal<L, P> {
    pub(crate) async fn open(store: L, mut state: P) -> Result<Self, CoordinatorError> {
        let expected = store.head();
        {
            let mut replay = store.replay(SeqId::FIRST);
            while let Some(envelope) = poll_fn(|cx| replay.as_mut().poll_next(cx)).await {
                state.apply(&envelope?)?;
            }
        }
        if state.head() != expected {
            return Err(CoordinatorError::InvalidHistory(
                "replay did not reach durable head",
            ));
        }
        Ok(Self {
            store,
            state,
            stopped: false,
        })
    }
    pub(crate) fn ensure_running(&self) -> Result<(), CoordinatorError> {
        if self.stopped {
            Err(CoordinatorError::Stopped)
        } else {
            Ok(())
        }
    }
    pub(crate) async fn commit(&mut self, record: Record) -> Result<(), CoordinatorError> {
        self.ensure_running()?;
        // Set before awaiting: cancellation and uncertain persistence require reopen.
        self.stopped = true;
        let envelopes = self.store.append(vec![record.clone()]).await?;
        if envelopes.len() != 1 || envelopes.first().is_none_or(|e| e.record() != &record) {
            return Err(CoordinatorError::InvalidHistory(
                "store returned a different append",
            ));
        }
        let envelope = envelopes
            .first()
            .ok_or(CoordinatorError::InvalidHistory("empty append"))?;
        if Some(ChainHead::of(envelope)) != self.store.head() {
            return Err(CoordinatorError::InvalidHistory(
                "append did not reach durable head",
            ));
        }
        self.state.apply(envelope)?;
        self.stopped = false;
        Ok(())
    }
    pub(crate) fn into_store(self) -> L {
        self.store
    }
}
pub(crate) fn next_head(
    log: &LogId,
    head: Option<ChainHead>,
    envelope: &Envelope,
) -> Result<ChainHead, CoordinatorError> {
    match head {
        Some(head) => verify_from(head, std::iter::once(envelope.clone()))
            .map_err(|_| CoordinatorError::InvalidHistory("broken command chain")),
        None => verify(log, std::iter::once(envelope.clone()))
            .map_err(|_| CoordinatorError::InvalidHistory("foreign or broken command genesis"))?
            .ok_or(CoordinatorError::InvalidHistory("missing command envelope")),
    }
}
