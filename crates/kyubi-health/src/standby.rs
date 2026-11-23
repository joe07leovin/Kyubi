//! The warm standby's watch over a copy of the primary's health log (kept current by the link):
//! each new [`LeaseRenewed`] it finds counts as renewed when it is *seen here*, by this box's
//! elapsed time, and [`Standby`] decides. A takeover is never taken by this code: it says
//! `TakeOver` only when its caller supplies independently verified site exclusion for the next
//! generation, and `CannotFence` otherwise. This helper does not verify that precondition;
//! the real takeover command requires a site verifier, never a person's confirmation alone.
use crate::fence::{Decision, Standby};
use crate::record::LeaseRenewed;
use kyubi_core::{Limit, RowReader, SeqId};

/// Watches one copy of the primary's health log.
pub struct Watcher {
    standby: Standby,
    position: Option<SeqId>,
    page: Limit,
}

impl Watcher {
    /// A watcher started at `now_ms` (elapsed), judging leases against `takeover_ms`.
    pub fn new(takeover_ms: u64, now_ms: u64, page: Limit) -> Self {
        Self {
            standby: Standby::new(takeover_ms, now_ms),
            position: None,
            page,
        }
    }

    /// Reads what reached the copy since the last look, then decides at `now_ms`.
    ///
    /// # Errors
    /// The copy cannot be read.
    pub async fn look(
        &mut self,
        copy: &dyn RowReader,
        now_ms: u64,
        fenced: bool,
    ) -> Result<Decision, String> {
        loop {
            let rows = copy
                .rows_since(self.position, self.page)
                .await
                .map_err(|e| e.to_string())?;
            let Some(last) = rows.last() else { break };
            self.position = Some(last.id());
            for row in &rows {
                if let Some(Ok(lease)) = row.record().open::<LeaseRenewed>() {
                    self.standby.renewed(lease.fence, now_ms);
                }
            }
        }
        Ok(self.standby.decide(now_ms, fenced))
    }

    /// The highest fencing number seen in the copy.
    pub fn highest(&self) -> u64 {
        self.standby.highest()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use kyubi_core::testing::InMemoryLogStore;
    use kyubi_core::{EdgeId, LogId, LogStore, Record};

    fn lease(fence: u64) -> Record {
        Record::of(&LeaseRenewed {
            fence,
            holder: "box-a".into(),
            // The primary's clock, even far off, changes nothing: arrival here counts.
            at_ms: 4_000_000_000_000,
        })
        .unwrap()
    }

    #[tokio::test]
    async fn leases_arriving_keep_the_standby_waiting_and_silence_lets_it_take_over_only_when_fenced()
     {
        let mut copy = InMemoryLogStore::new(LogId::derived(EdgeId::new("edge-a").unwrap()));
        let mut watcher = Watcher::new(10_000, 0, Limit::new(16).unwrap());
        for at in (0..30_000).step_by(2_000) {
            copy.append(vec![lease(1)]).await.unwrap();
            assert_eq!(watcher.look(&copy, at, true).await.unwrap(), Decision::Wait);
        }
        assert_eq!(watcher.highest(), 1);
        // The primary goes silent.
        assert_eq!(
            watcher.look(&copy, 38_000, true).await.unwrap(),
            Decision::Wait
        );
        assert_eq!(
            watcher.look(&copy, 40_000, false).await.unwrap(),
            Decision::CannotFence { stale_ms: 12_000 }
        );
        assert_eq!(
            watcher.look(&copy, 40_000, true).await.unwrap(),
            Decision::TakeOver { fence: 2 }
        );
        // A late lease from the old primary makes it fresh again only if it is not older.
        copy.append(vec![lease(1)]).await.unwrap();
        assert_eq!(
            watcher.look(&copy, 41_000, true).await.unwrap(),
            Decision::Wait
        );
    }
}
