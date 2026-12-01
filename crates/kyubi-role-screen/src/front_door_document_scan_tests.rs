#![allow(clippy::unwrap_used)]
use super::{Receipt, ReceiptScan, WatchedFolders, read_watched};
use std::collections::BTreeSet;
use std::io::Write as _;

#[test]
fn watched_entries_resume_and_each_read_uses_the_size_at_open() {
    let dir = tempfile::tempdir().unwrap();
    let logs = dir.path().join("logbooks");
    std::fs::create_dir(&logs).unwrap();
    for i in 0..17 {
        std::fs::write(logs.join(format!("{i}.txt")), b"log").unwrap();
    }
    // Taken at the first look: what is proved here is the resume and the bound of each read.
    let mut scan = WatchedFolders::new(dir.path().into(), 2, 1);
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
        let batch = scan.batch(dir.path(), 1, std::num::NonZeroUsize::new(4096).unwrap());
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
    // Taken at the first look: what is proved here is the resume and the bound of each read.
    let mut scan = WatchedFolders::new(dir.path().into(), 2, 1);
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

/// Every input one look over the folders yields.
fn look(scan: &mut WatchedFolders) -> Vec<Vec<u8>> {
    scan.inputs(1 << 20)
        .map(|(_, _, bytes)| bytes.unwrap())
        .collect()
}

#[test]
fn a_file_written_slowly_in_chunks_is_taken_only_whole() {
    let dir = tempfile::tempdir().unwrap();
    let logs = dir.path().join("logbooks");
    std::fs::create_dir(&logs).unwrap();
    let path = logs.join("shift.txt");
    let chunks: Vec<Vec<u8>> = (0..6)
        .map(|n| format!("2026-11-22 06:0{n} EXAMPLE pump A line {n}\n").into_bytes())
        .collect();
    let mut scan = WatchedFolders::new(dir.path().into(), 64, 2);
    let mut taken = Vec::new();
    // The copier writes a chunk, the watcher looks, and again: each look sees it grown.
    for chunk in &chunks {
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .unwrap();
        file.write_all(chunk).unwrap();
        drop(file);
        taken.extend(look(&mut scan));
    }
    assert!(taken.is_empty(), "a part of the file was taken");
    // Done: it looks the same at the next look, and is taken then, whole (and only whole after).
    assert_eq!(look(&mut scan), [chunks.concat()]);
    assert_eq!(look(&mut scan), [chunks.concat()]);
}

#[cfg(windows)]
#[test]
fn a_file_its_writer_still_holds_open_is_not_taken() {
    let dir = tempfile::tempdir().unwrap();
    let logs = dir.path().join("logbooks");
    std::fs::create_dir(&logs).unwrap();
    let path = logs.join("shift.txt");
    let mut writer = std::fs::File::create(&path).unwrap();
    writer
        .write_all(b"2026-11-22 06:00 EXAMPLE pump A\n")
        .unwrap();
    writer.flush().unwrap();
    let mut scan = WatchedFolders::new(dir.path().into(), 64, 2);
    for _ in 0..4 {
        assert!(
            look(&mut scan).is_empty(),
            "taken while its writer holds it"
        );
    }
    drop(writer);
    // Released: it looked the same all along, and is taken at the next look.
    assert_eq!(
        look(&mut scan),
        [b"2026-11-22 06:00 EXAMPLE pump A\n".to_vec()]
    );
}

#[test]
fn a_file_gone_from_the_folders_is_forgotten_after_a_pass() {
    let dir = tempfile::tempdir().unwrap();
    let logs = dir.path().join("logbooks");
    std::fs::create_dir(&logs).unwrap();
    for name in ["a", "b"] {
        std::fs::write(logs.join(name), b"log").unwrap();
    }
    let mut scan = WatchedFolders::new(dir.path().into(), 64, 2);
    assert!(look(&mut scan).is_empty());
    assert_eq!(scan.looks.len(), 2);
    std::fs::remove_file(logs.join("a")).unwrap();
    assert_eq!(look(&mut scan).len(), 1);
    look(&mut scan);
    assert_eq!(scan.looks.len(), 1);
}
