//! Known-answer tests that freeze the WAL formats (ADR 0003).
//!
//! The expected bytes come from `tools/kat/kat.py`, an independent
//! implementation written from the ADR. `FRAME3` was regenerated with ADR 0002
//! amendments 2 and 3, since envelope 3's link changed, and every value with
//! the rename to Kyubi (ADR 0002 amendment 4: domain tags and magics). They are frozen from the first real
//! data onwards: a failure here means the on-disk format changed, which needs
//! a new format version, not an updated constant.

// Test-only file: fixtures are valid by construction.
#![allow(clippy::unwrap_used)]

use kyubi_core::{EdgeId, Envelope, LogId, SeqId};
use kyubi_wal::{FrameRead, LogMode, Manifest, SegmentHeader, encode_frame, read_frame};

/// Storage form of known-answer envelope 3 (`kat.py`: `stored3`).
const STORED3: &str = "0000000000000003673e1afa64744f275a3765147269cdd836b36bc21c89620955c011e76ee0d6320300000000000000107062672d73616c74732d656467653031010000000000000001000000000000000572616e676502a1b90a9ddf63769a79126dfdbc38704045022e4d70f435a37649f65e99f74a8f";
const FRAME3: &str = "53574c460100000078443b00010000000000000003673e1afa64744f275a3765147269cdd836b36bc21c89620955c011e76ee0d6320300000000000000107062672d73616c74732d656467653031010000000000000001000000000000000572616e676502a1b90a9ddf63769a79126dfdbc38704045022e4d70f435a37649f65e99f74a8f";
/// Frame of envelope 3 in version 2 (`kat.py`: `frame3_v2`).
const FRAME3_V2: &str = "53574c460200000078f7b7a7810000000000000003673e1afa64744f275a3765147269cdd836b36bc21c89620955c011e76ee0d6320300000000000000107062672d73616c74732d656467653031010000000000000001000000000000000572616e676502a1b90a9ddf63769a79126dfdbc38704045022e4d70f435a37649f65e99f74a8f";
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

/// Version 1 frames are no longer written (open records write version 2) but stay readable.
#[test]
fn frame_v1() {
    let envelope = Envelope::decode(&hex(STORED3)).unwrap();
    assert_eq!(
        read_frame(&hex(FRAME3)),
        Ok(FrameRead::Complete {
            envelope,
            len: hex(FRAME3).len()
        })
    );
}

#[test]
fn frame_v2() {
    let envelope = Envelope::decode(&hex(STORED3)).unwrap();
    let mut bytes = Vec::new();
    encode_frame(&envelope, &mut bytes).unwrap();
    assert_eq!(bytes, hex(FRAME3_V2));
    assert_eq!(
        read_frame(&hex(FRAME3_V2)),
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
