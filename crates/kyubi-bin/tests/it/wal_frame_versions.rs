#![expect(
    clippy::unwrap_used,
    reason = "Fixture construction deliberately panics on invalid test data"
)]
//! Frame versions: version 2 frames never need a kind's owner; version 1 frames (sealed
//! before open records) may hold a site after the body, read exactly with owners and as
//! "site unknown (old frame)" without; an unknown version is refused, never guessed.
use kyubi_command_contract::{command::CommandAudit, owners};
use kyubi_core::{EdgeId, Envelope, LogId, Record, RecordKind, SeqId, verify};
use kyubi_wal::{FrameRead, encode_frame, read_frame, read_frame_with};

fn log() -> LogId {
    LogId::raw(EdgeId::new("pbg-salts-edge01").unwrap())
}

/// Envelopes sealed before open records (the kyubi-core fixture), as stored bytes.
fn old_envelopes() -> Vec<Vec<u8>> {
    include_str!("../../../kyubi-core/tests/fixtures/log-before-open-records.txt")
        .lines()
        .map(|line| {
            let hex = line.split_once('\t').unwrap().0;
            (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
                .collect()
        })
        .collect()
}

/// A version 1 frame, written out as ADR 0003 specifies it.
fn v1_frame(payload: &[u8]) -> Vec<u8> {
    let len = u32::try_from(payload.len()).unwrap().to_be_bytes();
    let mut covered = vec![1];
    covered.extend_from_slice(&len);
    covered.extend_from_slice(payload);
    let mut out = b"SWLF".to_vec();
    out.push(1);
    out.extend_from_slice(&len);
    out.extend_from_slice(&crc32c::crc32c(&covered).to_be_bytes());
    out.extend_from_slice(payload);
    out
}

fn read(frame: &[u8], with_owners: bool) -> Envelope {
    let owners = if with_owners { owners() } else { Vec::new() };
    match read_frame_with(frame, &owners).unwrap() {
        FrameRead::Complete { envelope, len } => {
            assert_eq!(len, frame.len());
            envelope
        }
        FrameRead::Incomplete { .. } => panic!("whole frame read as incomplete"),
    }
}

/// A kind owned by this test whose body ends in an optional text: `1 ‖ length ‖ text`, the
/// same bytes as an old site after the body.
#[derive(Debug, PartialEq, Eq)]
struct Note(Option<String>);

impl RecordKind for Note {
    const NAMES: &'static [&'static str] = &["test.note"];
    fn encode_body(&self, enc: &mut kyubi_core::Encoder) {
        enc.option_tag(self.0.is_some());
        if let Some(text) = &self.0 {
            enc.text(text);
        }
    }
    fn decode_body(
        _: &str,
        _: u32,
        dec: &mut kyubi_core::Decoder<'_>,
    ) -> Result<Self, kyubi_core::DecodeError> {
        Ok(Note(if dec.option_tag()? {
            Some(dec.text()?.to_owned())
        } else {
            None
        }))
    }
}

#[test]
fn a_new_frame_whose_body_could_end_in_a_site_opens_without_owners_with_its_site_exact() {
    let note = Note(Some("plant-two".into()));
    let record = Record::of(&note).unwrap();
    let as_old = Envelope::seal(SeqId::FIRST, log().genesis(), record.clone());
    assert!(
        read(&v1_frame(&as_old.to_bytes()), false).site_unknown(),
        "the body ends like an old site"
    );
    let site = EdgeId::new("plant-one").unwrap();
    for (sealed, expected) in [
        (
            Envelope::seal(SeqId::FIRST, log().genesis(), record.clone()),
            log().edge,
        ),
        (
            Envelope::seal_at_site(SeqId::FIRST, log().genesis(), record, site.clone()),
            site.clone(),
        ),
    ] {
        let mut frame = Vec::new();
        encode_frame(&sealed, &mut frame).unwrap();
        let envelope = read(&frame, false);
        assert_eq!(envelope, sealed);
        assert_eq!(envelope.site(&log()), Ok(&expected));
        assert_eq!(envelope.open::<Note>().unwrap().unwrap(), note);
    }
}

#[test]
fn an_old_frame_with_a_site_after_the_body_opens_exactly_with_owners_and_is_unknown_without() {
    let site = EdgeId::new("plant-one").unwrap();
    let mut cases = 0;
    for payload in old_envelopes() {
        let frame = v1_frame(&payload);
        let opened = read(&frame, true);
        let unopened = read(&frame, false);
        assert_eq!(opened.to_bytes(), payload);
        assert_eq!(unopened.to_bytes(), payload);
        if CommandAudit::is(&opened.kind()) && opened.assigned_site().is_some() {
            cases += 1;
            assert_eq!(opened.site(&log()), Ok(&site));
            assert!(opened.open::<CommandAudit>().unwrap().is_ok());
            assert!(matches!(unopened.record(), Record::Unknown(_)));
            let unknown = unopened.site(&log()).unwrap_err();
            assert!(unknown.to_string().contains("unknown (old frame)"));
        }
    }
    assert!(cases > 0);
}

#[test]
fn a_log_of_old_then_new_frames_verifies_end_to_end() {
    let mut envelopes: Vec<Envelope> = old_envelopes()
        .iter()
        .map(|payload| read(&v1_frame(payload), true))
        .collect();
    for record in kyubi_command_contract::testing::records() {
        let last = envelopes.last().unwrap();
        let sealed = Envelope::seal(last.id().next().unwrap(), *last.hash(), record);
        let mut frame = Vec::new();
        encode_frame(&sealed, &mut frame).unwrap();
        assert_eq!(frame[4], 2);
        envelopes.push(read(&frame, false));
    }
    verify(&log(), &envelopes).unwrap();
    let without: Vec<Envelope> = old_envelopes()
        .iter()
        .map(|payload| read(&v1_frame(payload), false))
        .chain(envelopes[240..].iter().cloned())
        .collect();
    verify(&log(), &without).unwrap();
}

#[test]
fn an_unknown_frame_version_is_refused_with_a_plain_message() {
    let payload = &old_envelopes()[0];
    let mut frame = v1_frame(payload);
    frame[4] = 3;
    let error = read_frame(&frame).unwrap_err();
    assert_eq!(error.to_string(), "frame: unsupported version 3");
}
