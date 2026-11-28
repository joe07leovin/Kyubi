#![allow(clippy::unwrap_used)]
use super::{Receipt, ReceiptScan, WatchedFolders, read_watched};
use std::collections::BTreeSet;

#[test]
fn watched_entries_resume_and_each_read_uses_the_size_at_open() {
    let dir = tempfile::tempdir().unwrap();
    let logs = dir.path().join("logbooks");
    std::fs::create_dir(&logs).unwrap();
    for i in 0..17 {
        std::fs::write(logs.join(format!("{i}.txt")), b"log").unwrap();
    }
    let mut scan = WatchedFolders {
        root: dir.path().into(),
        entries: None,
        uploads: None,
        folder: 0,
        receipts: ReceiptScan::default(),
        entries_per_refresh: 2,
    };
    let mut seen = BTreeSet::new();
    while seen.len() < 17 {
        let batch = scan.batch();
        assert!(!batch.is_empty() && batch.len() <= 2);
        for (_, path) in batch {
            assert!(seen.insert(path.clone()));
            assert_eq!(read_watched(&path, 3).unwrap(), b"log");
            std::fs::write(&path, b"grew after discovery").unwrap();
            assert!(read_watched(&path, 3).is_err());
        }
    }
}

#[test]
fn receipt_scan_bounds_work_and_reaches_other_names_when_the_oldest_waits() {
    let dir = tempfile::tempdir().unwrap();
    for (version, name, at_ms) in [("later", "a", 2), ("first", "a", 1), ("other", "b", 3)] {
        let receipt = Receipt {
            version: version.into(),
            name: name.into(),
            at_ms,
            kind: "logbook".into(),
        };
        std::fs::write(
            dir.path().join(format!("{version}.json")),
            serde_json::to_vec(&receipt).unwrap(),
        )
        .unwrap();
    }
    let mut scan = ReceiptScan::default();
    let mut versions = Vec::new();
    for _ in 0..8 {
        let batch = scan.batch(dir.path(), 1);
        assert!(batch.len() <= 1 && scan.oldest.len() <= 1);
        versions.extend(batch.into_iter().map(|(r, _)| r.version));
    }
    assert_eq!(versions, ["first", "other"]);
}

#[test]
fn a_stalled_parser_does_not_prefetch_the_rest_of_the_batch() {
    let dir = tempfile::tempdir().unwrap();
    let logs = dir.path().join("logbooks");
    std::fs::create_dir(&logs).unwrap();
    for name in ["left", "right", "next"] {
        std::fs::write(logs.join(name), b"old").unwrap();
    }
    let mut scan = WatchedFolders {
        root: dir.path().into(),
        entries: None,
        uploads: None,
        folder: 0,
        receipts: ReceiptScan::default(),
        entries_per_refresh: 2,
    };
    let mut inputs = scan.inputs(3);
    let (first, _, bytes) = inputs.next().unwrap();
    assert_eq!(bytes.unwrap(), b"old");
    // The parser owns its first input. Change every other file before it asks for another.
    for entry in std::fs::read_dir(&logs).unwrap() {
        let path = entry.unwrap().path();
        if path.file_name().unwrap() != first.as_str() {
            std::fs::write(path, b"grew").unwrap();
        }
    }
    assert!(inputs.next().unwrap().2.is_err());
    assert!(inputs.next().is_none());
    drop(inputs);
    assert!(scan.inputs(3).next().unwrap().2.is_err());
}
