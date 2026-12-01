//! A log opened on `OwnedStorage` hands every file it makes to the owner, before the file is
//! named; an owner that refuses stops the creation, and no file is left at a live name.

use kyubi_wal::{FileOwner, OwnedStorage, Storage};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Recording {
    seen: Mutex<Vec<PathBuf>>,
    refuse: std::sync::atomic::AtomicBool,
}

impl FileOwner for Recording {
    fn own(&self, path: &Path) -> std::io::Result<()> {
        if self.refuse.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(std::io::Error::other("injected"));
        }
        self.seen
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(path.to_owned());
        Ok(())
    }
}

#[test]
fn every_file_made_is_handed_over_and_a_refusal_leaves_nothing() {
    let dir = tempfile::tempdir().expect("dir");
    let owner = Arc::new(Recording::default());
    let storage = OwnedStorage::new(owner.clone());
    let made = dir.path().join("a.seg");
    storage.create_new(&made).expect("made");
    let moved = dir.path().join("b.seg");
    storage.rename(&made, &moved).expect("renamed");
    let lock = dir.path().join("log.lock");
    let _guard = storage.lock_exclusive(&lock).expect("locked");
    let folder = dir.path().join("sub").join("deeper");
    storage.create_dir_all(&folder).expect("folder");
    {
        let seen = owner.seen.lock().expect("seen");
        for path in [&made, &lock, &folder] {
            assert!(
                seen.contains(path),
                "{} was not handed over",
                path.display()
            );
        }
    }
    owner
        .refuse
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let refused = dir.path().join("c.seg");
    assert!(storage.create_new(&refused).is_err());
    assert!(!refused.exists(), "no file is left at a live name");
    assert!(storage.rename(&moved, &dir.path().join("d.seg")).is_err());
    assert!(moved.exists(), "the file stays where it was");
}
