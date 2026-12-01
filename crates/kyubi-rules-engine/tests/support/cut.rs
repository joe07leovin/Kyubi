#![allow(clippy::expect_used, reason = "fixtures name their failures")]
//! Fault boundary over the existing store: persist a prefix, then fail or hang.
use kyubi_core::{
    BoxStream, ChainHead, Envelope, LogId, LogReplay, LogStore, LogStoreError, Record, SeqId,
};
#[derive(Debug)]
pub struct Cut<S> {
    pub store: S,
    pub read_floor: u64,
    pub remaining: Option<usize>,
    pub hang: bool,
    pub partial: Option<kyubi_wal::testing::FaultyStorage>,
}
impl<S: LogStore> LogReplay for Cut<S> {
    fn log(&self) -> &LogId {
        self.store.log()
    }
    fn replay(&self, from: SeqId) -> BoxStream<'_, Result<Envelope, LogStoreError>> {
        assert!(
            from.get() >= self.read_floor,
            "recovery read obsolete rules history"
        );
        self.store.replay(from)
    }
    fn head(&self) -> Option<ChainHead> {
        self.store.head()
    }
    fn checked_head(&self) -> Result<Option<ChainHead>, LogStoreError> {
        self.store.checked_head()
    }
}
#[async_trait::async_trait]
impl<S: LogStore> LogStore for Cut<S> {
    async fn append(&mut self, records: Vec<Record>) -> Result<Vec<Envelope>, LogStoreError> {
        let mut sealed = Vec::new();
        for record in records {
            if self.remaining == Some(0) {
                self.remaining = None;
                if self.hang {
                    if let Some(storage) = &self.partial {
                        storage.inject(kyubi_wal::testing::Fault::HangAfterPartialWrite {
                            written: 20,
                        });
                    } else {
                        kyubi_wal::testing::hang();
                    }
                } else {
                    return Err(LogStoreError::Storage(
                        std::io::Error::other("interrupted after durable prefix").into(),
                    ));
                }
            }
            sealed.extend(self.store.append(vec![record]).await?);
            if let Some(left) = &mut self.remaining {
                *left -= 1;
            }
        }
        Ok(sealed)
    }
}
