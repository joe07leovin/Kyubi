//! Known-answer tests that freeze the WAL formats (ADR 0003).
//!
//! The expected bytes come from `tools/kat/kat.py`, an independent
//! implementation written from the ADR. `FRAME3` was regenerated with ADR 0002
//! amendments 2 and 3, since envelope 3's link changed, and every value with
//! the rename to Selvedge (ADR 0002 amendment 4: domain tags and magics). They are frozen from the first real
//! data onwards: a failure here means the on-disk format changed, which needs
//! a new format version, not an updated constant.

// Test-only file: fixtures are valid by construction.
#![allow(clippy::unwrap_used)]

use selvedge_core::{EdgeId, Envelope, LogId, SeqId};
use selvedge_wal::{FrameRead, LogMode, Manifest, SegmentHeader, encode_frame, read_frame};

/// Storage form of known-answer envelope 3 (`kat.py`: `stored3`).
const STORED3: &str = "00000000000000036fcbb11b5fbb69e76885c6314b873772aa284184e191b621bd088d1c9ac3e6ce0300000000000000107062672d73616c74732d656467653031010000000000000001000000000000000572616e6765028b57dddb9253ae1bb01a1138d168cf13ad6b7ca27834dc68f16a3b5b292a08ef";
const FRAME3: &str = "53574c46010000007893d9ea8200000000000000036fcbb11b5fbb69e76885c6314b873772aa284184e191b621bd088d1c9ac3e6ce0300000000000000107062672d73616c74732d656467653031010000000000000001000000000000000572616e6765028b57dddb9253ae1bb01a1138d168cf13ad6b7ca27834dc68f16a3b5b292a08ef";
const SEGMENT_HEADER: &str = "53574c5301ace545b10fdc2f331a10b5fe0ba80adc28e9817c7df1a1d9555691042022f2c40000000000000001ace545b10fdc2f331a10b5fe0ba80adc28e9817c7df1a1d9555691042022f2c402971f7c";
const MANIFEST: &str = "53574c4d010100147062672d73616c74732d6564676530312f726177efc3cae8";

fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn raw_log() -> LogId {
    LogId::raw(EdgeId::new("pbg-salts-edge01").unwrap())
}

#[test]
fn frame_v1() {
    let envelope = Envelope::decode(&hex(STORED3)).unwrap();
    let mut bytes = Vec::new();
    encode_frame(&envelope, &mut bytes).unwrap();
    assert_eq!(bytes, hex(FRAME3));
    assert_eq!(
        read_frame(&hex(FRAME3)),
        Ok(FrameRead::Complete {
            envelope,
            len: bytes.len()
        })
    );
}

#[test]
fn segment_header_v1() {
    let log = raw_log();
    let header = SegmentHeader::new(&log, SeqId::FIRST, log.genesis());
    assert_eq!(header.encode().to_vec(), hex(SEGMENT_HEADER));
    assert_eq!(SegmentHeader::decode(&hex(SEGMENT_HEADER)), Ok(header));
}

#[test]
fn manifest_v1() {
    let manifest = Manifest {
        log: raw_log(),
        mode: LogMode::Sealing,
    };
    assert_eq!(manifest.encode(), hex(MANIFEST));
    assert_eq!(Manifest::decode(&hex(MANIFEST)), Ok(manifest));
}
