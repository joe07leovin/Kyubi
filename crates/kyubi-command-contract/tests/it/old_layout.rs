#![expect(
    clippy::unwrap_used,
    reason = "Fixture construction deliberately panics on invalid test data"
)]
//! A command record sealed before open records, with its site after the body: read with its
//! owner it opens and keeps its exact site; read without, it stays unopened, its site is
//! unknown (never the log's own box) and the chain still verifies.
use kyubi_command_contract::command::CommandAudit;
use kyubi_core::{EdgeId, Envelope, LogId, Record, RecordKind, verify};

fn frames() -> Vec<Vec<u8>> {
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

#[test]
fn an_old_site_trailer_opens_exactly_with_its_owner_and_is_unknown_without() {
    let log = LogId::raw(EdgeId::new("pbg-salts-edge01").unwrap());
    let site = EdgeId::new("plant-one").unwrap();
    let owners = kyubi_command_contract::owners();
    let (mut with, mut without) = (Vec::new(), Vec::new());
    let mut cases = 0;
    for bytes in frames() {
        let opened = Envelope::decode_old(&bytes, &owners).unwrap();
        let unopened = Envelope::decode_old(&bytes, &[]).unwrap();
        assert_eq!(opened.to_bytes(), bytes);
        assert_eq!(unopened.to_bytes(), bytes);
        assert_eq!(opened.hash(), unopened.hash());
        if CommandAudit::is(&opened.kind()) && opened.assigned_site().is_some() {
            cases += 1;
            assert_eq!(opened.site(&log), Ok(&site));
            assert!(opened.open::<CommandAudit>().unwrap().is_ok());
            assert!(matches!(unopened.record(), Record::Unknown(_)));
            let unknown = unopened.site(&log).unwrap_err();
            assert_eq!(unknown.kind, unopened.kind());
            assert!(unopened.identity(&log).is_err());
        }
        with.push(opened);
        without.push(unopened);
    }
    assert!(
        cases > 0,
        "the fixture holds old command frames with a site after the body"
    );
    verify(&log, &with).unwrap();
    verify(&log, &without).unwrap();
}
