//! The import rules (ADR 0004): which envelopes of an incoming batch are
//! already stored, which are new, and when a batch must be rejected.
//!
//! Every [`LogImport`](crate::LogImport) implementation applies these
//! rules through [`plan_import`], so they are written once.

use crate::chain::{ChainHead, verify, verify_from};
use crate::envelope::Envelope;
use crate::error::{ChainError, ChainFault, ImportError};
use crate::id::{Hash32, SeqId};
use crate::log::LogId;

/// The outcome of a successful import.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportReceipt {
    /// Envelopes newly stored.
    pub imported: usize,
    /// Envelopes that were already stored with the same hash (re-sends).
    pub already_present: usize,
    /// The log's head after the import: id and hash. `None` only for an
    /// empty log receiving an empty batch.
    pub head: Option<ChainHead>,
}

/// What an import will do, decided before anything is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportPlan {
    /// The first `already_present` envelopes of the batch are stored already.
    pub already_present: usize,
    /// The head once the new envelopes (the rest of the batch) are stored.
    pub head: Option<ChainHead>,
}

impl ImportPlan {
    /// The receipt for this plan once the new envelopes are durable.
    pub fn receipt(&self, batch_len: usize) -> ImportReceipt {
        ImportReceipt {
            imported: batch_len - self.already_present,
            already_present: self.already_present,
            head: self.head,
        }
    }
}

/// Decides how `batch` is imported into `log`, whose current head is `head`.
///
/// `stored_hash` returns the stored hash at an id at or below `head`. The
/// rules:
///
/// 1. Ids in the batch must be consecutive.
/// 2. Envelopes at or below the head are re-sends: each must have the stored
///    hash at its id. A different hash is [`ImportError::Fork`].
/// 3. The remaining envelopes must continue the chain: from the head, or from
///    `log`'s genesis for an empty log. Anything else is [`ImportError::Chain`].
///
/// Chain error indexes are positions in `batch`.
///
/// # Errors
/// Stored-hash lookup fails, a replay conflicts with a stored hash, or new envelopes do not continue the local chain with consecutive ids and predecessor hashes.
pub fn plan_import<F>(
    log: &LogId,
    head: Option<ChainHead>,
    batch: &[Envelope],
    mut stored_hash: F,
) -> Result<ImportPlan, ImportError>
where
    F: FnMut(SeqId) -> Result<Hash32, ImportError>,
{
    for (index, pair) in batch.windows(2).enumerate() {
        let (prev, next) = (&pair[0], &pair[1]);
        let expected = prev.id().next().map_err(|_| {
            chain_error(index + 1, next, ChainFault::SeqOverflow { last: prev.id() })
        })?;
        if next.id() != expected {
            return Err(chain_error(
                index + 1,
                next,
                ChainFault::UnexpectedId {
                    expected,
                    found: next.id(),
                },
            ));
        }
    }

    let head_id = head.map_or(0, |h| h.id().get());
    let already_present = batch.iter().take_while(|e| e.id().get() <= head_id).count();
    for envelope in &batch[..already_present] {
        let stored = stored_hash(envelope.id())?;
        if stored != *envelope.hash() {
            return Err(ImportError::Fork {
                log: log.clone(),
                id: envelope.id(),
                stored,
                received: *envelope.hash(),
            });
        }
    }

    let new = &batch[already_present..];
    let offset = |mut e: ChainError| {
        e.index += already_present;
        ImportError::Chain(e)
    };
    let head = match head {
        None => verify(log, new).map_err(offset)?,
        Some(h) => Some(verify_from(h, new).map_err(offset)?),
    };
    Ok(ImportPlan {
        already_present,
        head,
    })
}

fn chain_error(index: usize, envelope: &Envelope, fault: ChainFault) -> ImportError {
    ImportError::Chain(ChainError {
        index,
        id: envelope.id(),
        fault,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chain::Chain;
    use crate::log::{EdgeId, RecordRef};
    use crate::record::{CheckId, CheckOutcome, Record};

    fn log() -> LogId {
        LogId::raw(EdgeId::new("pbg-salts-edge01").unwrap())
    }

    fn source(len: u64) -> Vec<Envelope> {
        let mut chain = Chain::new(log());
        (1..=len)
            .map(|n| {
                chain
                    .append(Record::CheckResult {
                        subject: RecordRef {
                            log: log(),
                            seq: SeqId::new(n).unwrap(),
                        },
                        check: CheckId::new("range").unwrap(),
                        outcome: CheckOutcome::Pass,
                    })
                    .unwrap()
            })
            .collect()
    }

    fn lookup(stored: &[Envelope]) -> impl FnMut(SeqId) -> Result<Hash32, ImportError> + '_ {
        |id| Ok(*stored[id.get() as usize - 1].hash())
    }

    #[test]
    fn chain_error_index_counts_from_batch_start() {
        let src = source(6);
        let head = ChainHead::of(&src[2]);
        // Batch: 2, 3 (re-sends), then 5 (gap) at batch index 2.
        let batch = [src[1].clone(), src[2].clone(), src[4].clone()];
        let err = plan_import(&log(), Some(head), &batch, lookup(&src)).unwrap_err();
        match err {
            ImportError::Chain(e) => assert_eq!((e.index, e.id.get()), (2, 5)),
            other => panic!("expected a chain error, got {other:?}"),
        }
    }

    #[test]
    fn overlap_only_never_reads_beyond_head() {
        let src = source(3);
        let head = ChainHead::of(&src[2]);
        let mut reads = Vec::new();
        let plan = plan_import(&log(), Some(head), &src[1..], |id| {
            reads.push(id.get());
            Ok(*src[id.get() as usize - 1].hash())
        })
        .unwrap();
        assert_eq!(reads, [2, 3]);
        assert_eq!(plan.receipt(2).imported, 0);
        assert_eq!(plan.head, Some(head));
    }

    #[test]
    fn lookup_failure_is_returned() {
        let src = source(2);
        let head = ChainHead::of(&src[1]);
        let err = plan_import(&log(), Some(head), &src, |_| {
            Err(ImportError::Storage("disk".into()))
        })
        .unwrap_err();
        assert!(matches!(err, ImportError::Storage(_)));
    }
}
