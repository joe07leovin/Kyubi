//! Known answers for the archive's own hashes, from the independent reference
//! (`tools/kat/archive_kat.py`, written from the design): `row_sha`, the ledger digest and a
//! chapter's link. A change here is a format change every reader and archive feels.
use crate::table::{Disposition, LedgerRow, chain, link, row_sha};
use kyubi_clr::output::{Cell, ColumnType};
use sha2::{Digest, Sha256};

fn sha(b: &[u8]) -> [u8; 32] {
    Sha256::digest(b).into()
}

#[test]
fn the_archive_hashes_match_the_independent_reference() {
    let cells = [
        (ColumnType::Text, Cell::Text("pump".into())),
        (ColumnType::I64, Cell::Null(ColumnType::I64)),
        (ColumnType::U64, Cell::U64(u64::MAX)),
        (ColumnType::F64, Cell::F64(-0.25)),
        (ColumnType::Bool, Cell::Bool(true)),
        (ColumnType::U8, Cell::U8(192)),
        (ColumnType::Bytes, Cell::Bytes(vec![0, 255])),
        (ColumnType::TimeMs, Cell::TimeMs(1_700_000_000_000)),
    ];
    let row = row_sha("readings", 7, cells.iter().map(|(t, c)| (*t, c))).unwrap();
    assert_eq!(
        kyubi_fs::hex::encode(&row),
        "c382a062d3c3a16df44835b2c8d0dd8693de26527c236a24e482735b87088208"
    );
    let rows = [
        LedgerRow {
            position: 7,
            hash: sha(b"h7"),
            prev_hash: sha(b"h6"),
            kind: 1,
            disposition: Disposition::Written,
            table: Some("readings".into()),
            why: None,
            format: "readable-row@4".into(),
            losses: vec![("value_text".into(), "text holding NUL".into())],
            row_sha: Some(row),
        },
        LedgerRow {
            position: 8,
            hash: sha(b"h8"),
            prev_hash: sha(b"h7"),
            kind: 3,
            disposition: Disposition::NotSent,
            table: None,
            why: Some("a check's outcome".into()),
            format: "readable-row@4".into(),
            losses: Vec::new(),
            row_sha: None,
        },
    ];
    let digest = rows.iter().fold([0; 32], |d, r| chain(d, r));
    assert_eq!(
        kyubi_fs::hex::encode(&digest),
        "b56bc65676d5361fed400f09123d9d859a76200077d808133a5ea24eb459e1a8"
    );
    assert_eq!(
        kyubi_fs::hex::encode(&link(7, 8, digest, [1, 1, 0], None)),
        "3d7129d7d653614788edb6a5a8721ac603b199661b6577639a09b91f0f9b1a69"
    );
    assert_eq!(
        kyubi_fs::hex::encode(&link(7, 8, digest, [1, 1, 0], Some(sha(b"previous")))),
        "d7342a5192d58de05be9c1de368ed58acb90c763876ceb3602e049cca6db905e"
    );
}
