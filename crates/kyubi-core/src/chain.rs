//! The hash chain: building it one record at a time and verifying it.
//!
//! Each envelope's `prev_hash` is the hash of the envelope before it, and ids
//! increase by exactly one from [`SeqId::FIRST`]. The first envelope links to
//! its log's [`LogId::genesis`], so a chain only verifies as the log it was
//! sealed for. Rewriting any envelope
//! (and resealing it) breaks the link of the envelope after it. Rewriting the
//! *last* envelope is only detectable against a trusted [`ChainHead`], which
//! is why [`verify_from`] and stored heads exist.

use std::borrow::Borrow;

use crate::envelope::Envelope;
use crate::error::{ChainError, ChainFault, ValueError};
use crate::id::{Hash32, SeqId};
use crate::log::LogId;
use crate::record::Record;

/// The last envelope of a chain: its id and hash. Enough to extend or verify the chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChainHead {
    id: SeqId,
    hash: Hash32,
}

impl ChainHead {
    /// A head from its parts, for example as stored by a consumer or in a
    /// file. Verify it against the log before relying on it.
    pub fn new(id: SeqId, hash: Hash32) -> Self {
        Self { id, hash }
    }

    /// The head after `envelope` has been appended.
    pub fn of(envelope: &Envelope) -> Self {
        Self {
            id: envelope.id(),
            hash: *envelope.hash(),
        }
    }

    /// Id of the last envelope.
    pub fn id(&self) -> SeqId {
        self.id
    }

    /// Hash of the last envelope.
    pub fn hash(&self) -> &Hash32 {
        &self.hash
    }
}

/// Seals records into one log's chain, one after another.
///
/// The single writer of a log owns one `Chain`. It starts empty for a new log
/// or resumes from the head found by replay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chain {
    log: LogId,
    head: Option<ChainHead>,
}

impl Chain {
    /// An empty chain for `log`; the first append gets [`SeqId::FIRST`] and `log.genesis()`.
    pub fn new(log: LogId) -> Self {
        Self { log, head: None }
    }

    /// A chain for `log` continuing after `head`.
    pub fn resume(log: LogId, head: ChainHead) -> Self {
        Self {
            log,
            head: Some(head),
        }
    }

    /// The log this chain belongs to.
    pub fn log(&self) -> &LogId {
        &self.log
    }

    /// The current head, or `None` if nothing has been appended.
    pub fn head(&self) -> Option<ChainHead> {
        self.head
    }

    /// Seals `record` as the next envelope and advances the head.
    ///
    /// # Errors
    /// The sequence space is exhausted.
    pub fn append(&mut self, record: Record) -> Result<Envelope, ValueError> {
        self.append_at_site(record, None)
    }

    /// Continue the same chain with site attribution captured at enrolment.
    ///
    /// # Errors
    /// Returns the sequence overflow error when the chain cannot advance.
    pub fn append_at_site(
        &mut self,
        record: Record,
        site: Option<&crate::EdgeId>,
    ) -> Result<Envelope, ValueError> {
        if let Record::Rules(value) = &record {
            value.validate()?;
            if self.log.kind != value.log_kind() {
                return Err(ValueError::InvalidRules {
                    reason: crate::rules::Refusal::LogKind,
                });
            }
        }
        let (id, prev_hash) = match self.head {
            None => (SeqId::FIRST, self.log.genesis()),
            Some(head) => (head.id.next()?, head.hash),
        };
        let envelope = match site {
            Some(site) => Envelope::seal_at_site(id, prev_hash, record, site.clone()),
            None => Envelope::seal(id, prev_hash, record),
        };
        self.head = Some(ChainHead::of(&envelope));
        Ok(envelope)
    }
}

/// Verifies a chain that starts at `log`'s genesis.
///
/// Returns the final head (`None` for an empty sequence) or the first failure,
/// with its index in `envelopes` and its id. A chain sealed for another log
/// fails at index 0 with [`ChainFault::BrokenLink`].
///
/// # Errors
/// A sequence is not the expected next id, a predecessor hash differs from the expected chain position, or the sequence overflows.
pub fn verify<I>(log: &LogId, envelopes: I) -> Result<Option<ChainHead>, ChainError>
where
    I: IntoIterator,
    I::Item: Borrow<Envelope>,
{
    verify_after(Position::Genesis(log.genesis()), envelopes)
}

/// Verifies envelopes that continue the chain after a known `head`,
/// for example the head reached by an earlier replay.
///
/// Returns the final head (`head` itself for an empty sequence) or the first
/// failure, with its index in `envelopes` and its id.
///
/// # Errors
/// A sequence or predecessor hash does not continue `head`, or the sequence overflows.
pub fn verify_from<I>(head: ChainHead, envelopes: I) -> Result<ChainHead, ChainError>
where
    I: IntoIterator,
    I::Item: Borrow<Envelope>,
{
    verify_after(Position::After(head), envelopes).map(|last| last.unwrap_or(head))
}

/// Where verification starts: before a log's first envelope, or after a known head.
#[derive(Clone, Copy)]
enum Position {
    Genesis(Hash32),
    After(ChainHead),
}

fn verify_after<I>(mut position: Position, envelopes: I) -> Result<Option<ChainHead>, ChainError>
where
    I: IntoIterator,
    I::Item: Borrow<Envelope>,
{
    let mut head = None;
    for (index, envelope) in envelopes.into_iter().enumerate() {
        let envelope = envelope.borrow();
        let fail = |fault| ChainError {
            index,
            id: envelope.id(),
            fault,
        };
        let (expected_id, expected_prev) = match position {
            Position::Genesis(genesis) => (SeqId::FIRST, genesis),
            Position::After(h) => {
                let next =
                    h.id.next()
                        .map_err(|_| fail(ChainFault::SeqOverflow { last: h.id }))?;
                (next, h.hash)
            }
        };
        if envelope.id() != expected_id {
            return Err(fail(ChainFault::UnexpectedId {
                expected: expected_id,
                found: envelope.id(),
            }));
        }
        if *envelope.prev_hash() != expected_prev {
            return Err(fail(ChainFault::BrokenLink {
                expected: expected_prev,
                found: *envelope.prev_hash(),
            }));
        }
        let reached = ChainHead::of(envelope);
        position = Position::After(reached);
        head = Some(reached);
    }
    Ok(head)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::log::{EdgeId, RecordRef};
    use crate::record::{CheckId, CheckOutcome};

    fn log() -> LogId {
        LogId::raw(EdgeId::new("pbg-salts-edge01").unwrap())
    }

    fn record(n: u64) -> Record {
        Record::CheckResult {
            subject: RecordRef {
                log: log(),
                seq: SeqId::new(n).unwrap(),
            },
            check: CheckId::new("range").unwrap(),
            outcome: CheckOutcome::Pass,
        }
    }

    fn chain_of(len: u64) -> Vec<Envelope> {
        let mut chain = Chain::new(log());
        (1..=len)
            .map(|n| chain.append(record(n)).unwrap())
            .collect()
    }

    fn seq(n: u64) -> SeqId {
        SeqId::new(n).unwrap()
    }

    #[test]
    fn first_envelope_is_genesis() {
        let first = Chain::new(log()).append(record(1)).unwrap();
        assert_eq!(first.id(), SeqId::FIRST);
        assert_eq!(*first.prev_hash(), log().genesis());
    }

    #[test]
    fn append_links_to_previous() {
        let envs = chain_of(3);
        assert_eq!(envs[1].id(), seq(2));
        assert_eq!(envs[1].prev_hash(), envs[0].hash());
        assert_eq!(envs[2].prev_hash(), envs[1].hash());
    }

    #[test]
    fn resumed_chain_continues_ids_and_links() {
        let envs = chain_of(2);
        let mut resumed = Chain::resume(log(), ChainHead::of(&envs[1]));
        let third = resumed.append(record(3)).unwrap();
        assert_eq!(third, chain_of(3)[2]);
    }

    #[test]
    fn append_after_max_id_overflows() {
        let last = Envelope::seal(seq(u64::MAX), log().genesis(), record(1));
        let mut chain = Chain::resume(log(), ChainHead::of(&last));
        assert_eq!(chain.append(record(2)), Err(ValueError::SeqOverflow));
    }

    #[test]
    fn chain_of_another_log_fails_at_genesis() {
        let other = LogId::derived(EdgeId::new("pbg-salts-edge01").unwrap());
        let err = verify(&other, chain_of(2)).unwrap_err();
        assert_eq!((err.index, err.id), (0, SeqId::FIRST));
        assert_eq!(
            err.fault,
            ChainFault::BrokenLink {
                expected: other.genesis(),
                found: log().genesis(),
            }
        );
    }

    #[test]
    fn verify_empty() {
        assert_eq!(verify(&log(), Vec::<Envelope>::new()), Ok(None));
        let head = ChainHead::of(&chain_of(1)[0]);
        assert_eq!(verify_from(head, Vec::<Envelope>::new()), Ok(head));
    }

    #[test]
    fn verify_accepts_valid_chain_and_returns_last_head() {
        let envs = chain_of(5);
        assert_eq!(verify(&log(), &envs), Ok(Some(ChainHead::of(&envs[4]))));
    }

    #[test]
    fn verify_rejects_chain_not_starting_at_first_id() {
        let envs = chain_of(3);
        let err = verify(&log(), &envs[1..]).unwrap_err();
        assert_eq!((err.index, err.id), (0, seq(2)));
        assert!(matches!(err.fault, ChainFault::UnexpectedId { .. }));
    }

    #[test]
    fn verify_rejects_first_envelope_not_linked_to_genesis() {
        let bad = Envelope::seal(SeqId::FIRST, Hash32::from_bytes([7; 32]), record(1));
        let err = verify(&log(), [bad]).unwrap_err();
        assert_eq!((err.index, err.id), (0, SeqId::FIRST));
        assert_eq!(
            err.fault,
            ChainFault::BrokenLink {
                expected: log().genesis(),
                found: Hash32::from_bytes([7; 32]),
            }
        );
    }

    #[test]
    fn verify_reports_gap_duplicate_and_reorder_at_first_failure() {
        let envs = chain_of(4);
        let expect_id = |seq_: Vec<Envelope>, index, found: u64, expected: u64| {
            let err = verify(&log(), &seq_).unwrap_err();
            assert_eq!(err.index, index);
            assert_eq!(err.id, seq(found));
            assert_eq!(
                err.fault,
                ChainFault::UnexpectedId {
                    expected: seq(expected),
                    found: seq(found),
                }
            );
        };
        // gap: 1, 2, 4
        expect_id(
            vec![envs[0].clone(), envs[1].clone(), envs[3].clone()],
            2,
            4,
            3,
        );
        // duplicate: 1, 2, 2
        expect_id(
            vec![envs[0].clone(), envs[1].clone(), envs[1].clone()],
            2,
            2,
            3,
        );
        // reorder: 1, 3, 2
        expect_id(
            vec![envs[0].clone(), envs[2].clone(), envs[1].clone()],
            1,
            3,
            2,
        );
    }

    #[test]
    fn verify_detects_resealed_rewrite_at_next_envelope() {
        let mut envs = chain_of(3);
        envs[1] = Envelope::seal(seq(2), *envs[0].hash(), record(99));
        let err = verify(&log(), &envs).unwrap_err();
        assert_eq!((err.index, err.id), (2, seq(3)));
        assert!(matches!(err.fault, ChainFault::BrokenLink { .. }));
    }

    #[test]
    fn verify_from_continues_after_head() {
        let envs = chain_of(5);
        let head = verify(&log(), &envs[..2]).unwrap().unwrap();
        assert_eq!(verify_from(head, &envs[2..]), Ok(ChainHead::of(&envs[4])));
    }

    #[test]
    fn verify_from_reports_index_relative_to_its_input() {
        let envs = chain_of(5);
        let head = ChainHead::of(&envs[1]);
        let err = verify_from(head, [&envs[2], &envs[4]]).unwrap_err();
        assert_eq!((err.index, err.id), (1, seq(5)));
    }

    #[test]
    fn verify_from_rejects_wrong_head() {
        let envs = chain_of(3);
        let other = Envelope::seal(seq(2), Hash32::from_bytes([1; 32]), record(9));
        let err = verify_from(ChainHead::of(&other), &envs[2..]).unwrap_err();
        assert_eq!((err.index, err.id), (0, seq(3)));
        assert!(matches!(err.fault, ChainFault::BrokenLink { .. }));
    }

    #[test]
    fn verify_from_max_id_head_overflows() {
        let last = Envelope::seal(seq(u64::MAX), log().genesis(), record(1));
        let next = Envelope::seal(SeqId::FIRST, *last.hash(), record(2));
        let err = verify_from(ChainHead::of(&last), [next]).unwrap_err();
        assert_eq!(
            err.fault,
            ChainFault::SeqOverflow {
                last: seq(u64::MAX)
            }
        );
    }
}
