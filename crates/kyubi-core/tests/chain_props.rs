#![expect(
    clippy::unwrap_used,
    reason = "Fixture construction deliberately panics on invalid test data"
)]
//! Property tests for the hash chain.
//!
//! Failing cases are saved to `chain_props.proptest-regressions` next to this
//! file and replayed on every run; that file is committed.

// Test-only file: strategies build fixtures from values that are valid by construction.

use kyubi_core::testing::sample_log;
use kyubi_core::testing::strategies::{log_id, record, records};
use kyubi_core::{
    Chain, ChainFault, ChainHead, Envelope, EnvelopeError, Hash32, Record, verify, verify_from,
};
use proptest::prelude::*;
use proptest::sample::Index;

fn build(records: Vec<Record>) -> Vec<Envelope> {
    let mut chain = Chain::new(sample_log());
    records
        .into_iter()
        .map(|r| chain.append(r).unwrap())
        .collect()
}

proptest! {
    #[test]
    fn a_chain_only_verifies_as_its_own_log(records in records(1), other in log_id()) {
        prop_assume!(other != sample_log());
        let envs = build(records);
        let err = verify(&other, &envs).unwrap_err();
        prop_assert_eq!(err.index, 0);
        let is_broken_link = matches!(err.fault, ChainFault::BrokenLink { .. });
        prop_assert!(is_broken_link);
    }

    #[test]
    fn appended_records_always_verify(records in records(0)) {
        let mut chain = Chain::new(sample_log());
        let envs: Vec<Envelope> = records.into_iter().map(|r| chain.append(r).unwrap()).collect();
        prop_assert_eq!(verify(&sample_log(), &envs), Ok(chain.head()));
        prop_assert_eq!(chain.head(), envs.last().map(ChainHead::of));
    }

    #[test]
    fn hashing_is_deterministic(records in records(1)) {
        prop_assert_eq!(build(records.clone()), build(records));
    }

    #[test]
    fn resealed_rewrite_breaks_the_next_link(
        records in records(1),
        at in any::<Index>(),
        replacement in record(),
    ) {
        let original = build(records);
        let k = at.index(original.len());
        prop_assume!(*original[k].record() != replacement);
        let mut envs = original.clone();
        envs[k] = Envelope::seal(envs[k].id(), *envs[k].prev_hash(), replacement);

        if k + 1 < envs.len() {
            let err = verify(&sample_log(), &envs).unwrap_err();
            prop_assert_eq!(err.index, k + 1);
            prop_assert_eq!(err.id, envs[k + 1].id());
            let is_broken_link = matches!(err.fault, ChainFault::BrokenLink { .. });
            prop_assert!(is_broken_link);
        } else {
            // A rewritten last envelope still forms a chain; only a trusted head exposes it.
            let head = verify(&sample_log(), &envs).unwrap().unwrap();
            prop_assert_ne!(head, ChainHead::of(&original[k]));
        }
    }

    #[test]
    fn rewrite_without_reseal_fails_hash_check(
        records in records(1),
        at in any::<Index>(),
        replacement in record(),
    ) {
        let envs = build(records);
        let k = at.index(envs.len());
        prop_assume!(*envs[k].record() != replacement);
        let result = Envelope::from_parts(envs[k].id(), *envs[k].prev_hash(), replacement, *envs[k].hash());
        let is_mismatch = matches!(result, Err(EnvelopeError::HashMismatch { .. }));
        prop_assert!(is_mismatch);
    }

    #[test]
    fn removed_envelope_fails_at_its_position(records in records(2), at in any::<Index>()) {
        let mut envs = build(records);
        let k = at.index(envs.len() - 1);
        envs.remove(k);
        let err = verify(&sample_log(), &envs).unwrap_err();
        prop_assert_eq!(err.index, k);
        let is_unexpected_id = matches!(err.fault, ChainFault::UnexpectedId { .. });
        prop_assert!(is_unexpected_id);
    }

    #[test]
    fn duplicated_envelope_fails_at_the_copy(records in records(1), at in any::<Index>()) {
        let mut envs = build(records);
        let k = at.index(envs.len());
        envs.insert(k + 1, envs[k].clone());
        let err = verify(&sample_log(), &envs).unwrap_err();
        prop_assert_eq!(err.index, k + 1);
        let is_unexpected_id = matches!(err.fault, ChainFault::UnexpectedId { .. });
        prop_assert!(is_unexpected_id);
    }

    #[test]
    fn swapped_neighbours_fail_at_the_first(records in records(2), at in any::<Index>()) {
        let mut envs = build(records);
        let k = at.index(envs.len() - 1);
        envs.swap(k, k + 1);
        let err = verify(&sample_log(), &envs).unwrap_err();
        prop_assert_eq!(err.index, k);
        let is_unexpected_id = matches!(err.fault, ChainFault::UnexpectedId { .. });
        prop_assert!(is_unexpected_id);
    }

    #[test]
    fn verify_from_any_split_matches_full_verify(records in records(1), at in any::<Index>()) {
        let envs = build(records);
        let split = 1 + at.index(envs.len());
        let head = verify(&sample_log(), &envs[..split]).unwrap().unwrap();
        prop_assert_eq!(
            verify_from(head, &envs[split..]),
            Ok(verify(&sample_log(), &envs).unwrap().unwrap())
        );
    }

    #[test]
    fn verify_from_rejects_untrusted_head(
        records in records(2),
        at in any::<Index>(),
        bytes in any::<[u8; 32]>(),
    ) {
        let envs = build(records);
        let split = 1 + at.index(envs.len() - 1);
        let real = ChainHead::of(&envs[split - 1]);
        let forged = Envelope::seal(real.id(), Hash32::from_bytes(bytes), envs[0].record().clone());
        prop_assume!(*forged.hash() != *real.hash());
        let err = verify_from(ChainHead::of(&forged), &envs[split..]).unwrap_err();
        prop_assert_eq!(err.index, 0);
        let is_broken_link = matches!(err.fault, ChainFault::BrokenLink { .. });
        prop_assert!(is_broken_link);
    }
}
