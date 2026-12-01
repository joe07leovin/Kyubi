//! Hole 57 on a real, really filled volume: the free-space port measures it and the reserve gate
//! pauses below the reserve and resumes once space is freed.
//!
//! It fills the volume, so it runs only on a small volume made for it, named by
//! `KYUBI_SMALL_VOLUME` (a folder on that volume); without it the test says so and passes.
//! - macOS (no admin): `hdiutil create -size 16m -fs HFS+ -volname kyubi-small small.dmg`,
//!   `hdiutil attach small.dmg`, then `KYUBI_SMALL_VOLUME=/Volumes/kyubi-small`; detach after.
//! - Linux (needs root to mount): `sudo mount -t tmpfs -o size=16m tmpfs /mnt/kyubi-small`,
//!   `sudo chown $USER /mnt/kyubi-small`, then `KYUBI_SMALL_VOLUME=/mnt/kyubi-small`.
//! - Windows (needs an administrator to create and attach a VHD): `diskpart` with
//!   `create vdisk file=C:\kyubi-small.vhdx maximum=16 type=expandable`, `attach vdisk`,
//!   `create partition primary`, `format fs=ntfs quick`, `assign letter=K`, then
//!   `KYUBI_SMALL_VOLUME=K:\`.
#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]
use std::io::Write as _;

use kyubi_fs::free_space::{Change, FreeSpace, Gate, Reserve, System, is_full};

/// A batch's bound on the probe, as the collector passes it.
const BATCH: u64 = 64 * 1024;

#[test]
fn a_really_full_volume_pauses_the_gate_and_freeing_it_resumes() {
    let Some(volume) = std::env::var_os("KYUBI_SMALL_VOLUME") else {
        eprintln!("skipped: KYUBI_SMALL_VOLUME names no small volume to fill");
        return;
    };
    let folder = tempfile::tempdir_in(volume).unwrap();
    let before = System.measure(folder.path()).unwrap();
    assert!(
        before.total <= 1 << 30,
        "refusing to fill a volume of {} bytes: KYUBI_SMALL_VOLUME must be a small volume",
        before.total
    );
    let reserve = Reserve {
        bytes: before.available / 2,
        percent: 1,
        resume_margin: before.available / 8,
    };
    let mut gate = Gate::new(reserve);
    assert_eq!(gate.observe(before), Change::None);

    let filler = folder.path().join("filler");
    let mut file = std::fs::File::create(&filler).unwrap();
    let chunk = vec![0u8; 64 * 1024];
    let refused = loop {
        match file.write_all(&chunk).and_then(|()| file.sync_data()) {
            Ok(()) => {}
            Err(error) => break error,
        }
    };
    assert!(is_full(&refused), "the volume refused with {refused:?}");
    drop(file);
    let full = System.measure(folder.path()).unwrap();
    assert!(full.available < reserve.floor(full.total), "{full:?}");
    assert_eq!(gate.observe(full), Change::Paused);
    // A write the disk refuses: the probe (one batch, within the margin) is refused too and
    // leaves nothing.
    gate.full();
    let refused = System
        .probe(folder.path(), gate.probe_bytes(BATCH))
        .unwrap_err();
    assert!(is_full(&refused), "the probe was refused with {refused:?}");
    assert_eq!(
        std::fs::read_dir(folder.path()).unwrap().count(),
        1,
        "only the filler"
    );

    std::fs::remove_file(&filler).unwrap();
    let freed = System.measure(folder.path()).unwrap();
    assert_eq!(gate.observe(freed), Change::Probe, "{freed:?}");
    System
        .probe(folder.path(), gate.probe_bytes(BATCH))
        .unwrap();
    assert_eq!(gate.probed(true), Change::Resumed);
}
