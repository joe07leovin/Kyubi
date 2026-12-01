//! Capacity is measured at the requested existing directory, never a fallback drive.
#![allow(clippy::unwrap_used)]
#[test]
fn volume_measurement_is_consistent_and_missing_path_is_not_a_parent_fallback() {
    let directory = tempfile::tempdir().unwrap();
    let bytes = kyubi_fs::volume_bytes(directory.path()).unwrap();
    assert!(bytes.total > 0);
    assert!(bytes.free <= bytes.total);
    assert!(bytes.available <= bytes.total);
    assert!(kyubi_fs::volume_bytes(&directory.path().join("missing-volume")).is_err());
    let file = directory.path().join("regular-file");
    std::fs::write(&file, b"not a volume directory").unwrap();
    assert_eq!(
        kyubi_fs::volume_bytes(&file).unwrap_err().kind(),
        std::io::ErrorKind::NotADirectory
    );
}
