#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "fixtures name their failures"
)]
//! Observe the actual LogReplay port without changing stored envelopes.
use kyubi_core::{
    BoxStream, ChainHead, Envelope, LogId, LogReplay, LogStoreError, SeqId,
    testing::InMemoryLogStore,
};
use std::sync::Mutex;
pub struct ObservedReplay {
    pub store: InMemoryLogStore,
    pub starts: Mutex<Vec<u64>>,
}
impl LogReplay for ObservedReplay {
    fn log(&self) -> &LogId {
        self.store.log()
    }
    fn head(&self) -> Option<ChainHead> {
        self.store.head()
    }
    fn replay(&self, from: SeqId) -> BoxStream<'_, Result<Envelope, LogStoreError>> {
        self.starts.lock().unwrap().push(from.get());
        self.store.replay(from)
    }
}
