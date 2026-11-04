//! Property tests for the frame format: what recovery relies on.

// Test-only file: fixtures are valid by construction.
#![allow(clippy::unwrap_used)]

use proptest::prelude::*;
use proptest::sample::Index;
use selvedge_core::testing::sample_log;
use selvedge_core::testing::strategies::records;
use selvedge_core::{Chain, Envelope};
use selvedge_wal::{FrameRead, encode_frame, read_frame};

fn chain(records: Vec<selvedge_core::Record>) -> Vec<Envelope> {
    let mut chain = Chain::new(sample_log());
    records
        .into_iter()
        .map(|r| chain.append(r).unwrap())
        .collect()
}

/// Frames for `envelopes`, back to back, and the offset where each ends.
fn stream(envelopes: &[Envelope]) -> (Vec<u8>, Vec<usize>) {
    let mut bytes = Vec::new();
    let mut ends = Vec::new();
    for e in envelopes {
        encode_frame(e, &mut bytes).unwrap();
        ends.push(bytes.len());
    }
    (bytes, ends)
}

/// Reads frames from the start until something other than a complete frame.
/// An empty remainder reads as `Incomplete`, like any other short one.
fn read_all(mut buf: &[u8]) -> (Vec<Envelope>, Result<FrameRead, selvedge_wal::FormatError>) {
    let mut out = Vec::new();
    loop {
        match read_frame(buf) {
            Ok(FrameRead::Complete { envelope, len }) => {
                out.push(envelope);
                buf = &buf[len..];
            }
            other => return (out, other),
        }
    }
}

proptest! {
    #[test]
    fn frames_round_trip_back_to_back(records in records(1)) {
        let envelopes = chain(records);
        let (bytes, _) = stream(&envelopes);
        let (read, _) = read_all(&bytes);
        prop_assert_eq!(read, envelopes);
    }

    /// A crash can cut the last segment at any byte. Reading must return
    /// exactly the frames that are fully present, then report the rest as
    /// incomplete: never an error, never an invented envelope.
    #[test]
    fn a_cut_at_any_byte_keeps_whole_frames_and_reports_incomplete(
        records in records(1),
        at in any::<Index>(),
    ) {
        let envelopes = chain(records);
        let (bytes, ends) = stream(&envelopes);
        let cut = at.index(bytes.len());
        let (read, rest) = read_all(&bytes[..cut]);
        let whole = ends.iter().filter(|&&end| end <= cut).count();
        prop_assert_eq!(&read[..], &envelopes[..whole]);
        let is_incomplete = matches!(rest, Ok(FrameRead::Incomplete { .. }));
        prop_assert!(is_incomplete, "cut at {} gave {:?}", cut, rest);
    }

    /// Damage to any single bit of a frame is never read as a valid envelope.
    #[test]
    fn a_flipped_bit_never_yields_an_envelope(
        records in records(1),
        at in any::<Index>(),
        bit in 0u8..8,
    ) {
        let envelope = chain(records).pop().unwrap();
        let mut bytes = Vec::new();
        encode_frame(&envelope, &mut bytes).unwrap();
        let i = at.index(bytes.len());
        bytes[i] ^= 1 << bit;
        let complete = matches!(read_frame(&bytes), Ok(FrameRead::Complete { .. }));
        prop_assert!(!complete, "flip at byte {} bit {} was accepted", i, bit);
    }

    #[test]
    fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
        let _ = read_frame(&bytes);
        let _ = selvedge_wal::SegmentHeader::decode(&bytes);
        let _ = selvedge_wal::Manifest::decode(&bytes);
    }
}
