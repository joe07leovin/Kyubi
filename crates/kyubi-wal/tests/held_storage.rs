//! A log opened on `HeldStorage`: every file is reached through the held folder's handle, one
//! plain name at a time. A segment swapped for a link, or the folder swapped for a link, after
//! the folder was held and checked changes nothing outside it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use kyubi_core::testing::{RecordingAlarms, replay_all, sample_log, sample_records};
use kyubi_core::{LogStore as _, SeqId, TimestampMs};
use kyubi_wal::{HeldStorage, LogMode, Sealing, Storage, WalConfig, WalWriter};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[cfg(unix)]
fn account() -> kyubi_fs::Account {
    kyubi_fs::Account::current()
}

#[cfg(windows)]
fn account() -> kyubi_fs::Account {
    kyubi_fs::Account::resolve(&std::env::var("USERNAME").unwrap()).unwrap()
}

/// A link to a folder: a symbolic link on unix, a junction (no privilege needed) on Windows.
fn folder_link(at: &Path, to: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, at).unwrap();
    #[cfg(windows)]
    {
        // The target directory's path may carry forward slashes, which cmd reads as switches.
        let native = |p: &Path| p.to_string_lossy().replace('/', "\\");
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(native(at))
            .arg(native(to))
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
    }
}

/// A link to a file: a symbolic link on unix; on Windows (where a symbolic link needs a
/// privilege) a hard link, a second name the open refuses just the same.
fn file_link(at: &Path, to: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, at).unwrap();
    #[cfg(windows)]
    std::fs::hard_link(to, at).unwrap();
}

struct Env {
    // Under the target directory, not /tmp, which is tmpfs on many Linux hosts.
    temp: tempfile::TempDir,
}

impl Env {
    fn new() -> Self {
        let temp = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        std::fs::create_dir_all(temp.path().join("state")).unwrap();
        std::fs::create_dir_all(temp.path().join("outside")).unwrap();
        Self { temp }
    }
    fn state(&self) -> PathBuf {
        self.temp.path().join("state")
    }
    fn log(&self) -> PathBuf {
        self.state().join("log")
    }
    fn outside(&self) -> PathBuf {
        self.temp.path().join("outside")
    }

    fn held(&self) -> HeldStorage {
        let dir = kyubi_fs::HeldDir::make_within(&self.state(), Path::new("log"), &account())
            .expect("held");
        HeldStorage::new(dir, account())
    }

    fn config(&self, storage: Arc<dyn Storage>) -> WalConfig {
        WalConfig::builder(
            self.log(),
            sample_log(),
            LogMode::Sealing,
            Arc::new(RecordingAlarms::new()),
        )
        .plaintext("test fixture")
        .storage(storage)
        .clock(Arc::new(|| TimestampMs::new(1_761_739_200_000)))
        .build()
        .unwrap()
    }

    async fn write(&self, storage: Arc<dyn Storage>, from: u64, to: u64) {
        let mut writer = WalWriter::<Sealing>::open(self.config(storage))
            .await
            .unwrap();
        writer.append(sample_records(from..to)).await.unwrap();
        writer.close().await.unwrap();
    }

    fn segment(&self) -> PathBuf {
        let mut segments: Vec<PathBuf> = std::fs::read_dir(self.log())
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "seg"))
            .collect();
        segments.sort();
        segments.pop().expect("a segment")
    }
}

fn listing(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut all: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| {
            let e = e.unwrap();
            (
                e.file_name().to_string_lossy().into_owned(),
                std::fs::read(e.path()).unwrap_or_default(),
            )
        })
        .collect();
    all.sort();
    all
}

#[tokio::test]
async fn a_log_on_held_storage_is_written_reopened_and_every_file_is_the_accounts() {
    let env = Env::new();
    env.write(Arc::new(env.held()), 1, 4).await;
    env.write(Arc::new(env.held()), 4, 6).await;
    let writer = WalWriter::<Sealing>::open(env.config(Arc::new(env.held())))
        .await
        .unwrap();
    assert_eq!(replay_all(&writer, SeqId::FIRST).await.len(), 5);
    writer.close().await.unwrap();
    for entry in std::fs::read_dir(env.log()).unwrap() {
        let path = entry.unwrap().path();
        assert!(
            kyubi_fs::owned_by(&path, &account()).unwrap(),
            "{} is not the account's",
            path.display()
        );
    }
}

/// The segment the log will append to is swapped for a link to a copy of itself outside after
/// the folder was held and checked: recovery refuses it and nothing outside changes.
#[tokio::test]
async fn a_segment_swapped_for_a_link_after_the_check_is_refused_and_its_target_is_untouched() {
    let env = Env::new();
    env.write(Arc::new(env.held()), 1, 4).await;
    let segment = env.segment();
    let copy = env.outside().join("copy.seg");
    std::fs::copy(&segment, &copy).unwrap();
    let held = env.held();
    // The seam: between the check (held above) and the log's open.
    std::fs::remove_file(&segment).unwrap();
    file_link(&segment, &copy);
    let before = listing(&env.outside());
    let opened = WalWriter::<Sealing>::open(env.config(Arc::new(held))).await;
    let refused = opened.is_err();
    if let Ok(mut writer) = opened {
        let _ = writer.append(sample_records(4..6)).await;
        let _ = writer.close().await;
    }
    assert_eq!(listing(&env.outside()), before, "a byte outside changed");
    assert!(refused, "the log opened through a link");
}

/// The log folder is swapped for a link to a folder outside after it was held: the log is
/// still written in the folder that was held, and nothing outside changes.
#[tokio::test]
async fn a_log_folder_swapped_for_a_link_after_the_check_keeps_every_write_inside() {
    let env = Env::new();
    env.write(Arc::new(env.held()), 1, 4).await;
    let held = env.held();
    let moved = env.temp.path().join("moved");
    std::fs::rename(env.log(), &moved).unwrap();
    folder_link(&env.log(), &env.outside());
    let before = listing(&env.outside());
    let mut writer = WalWriter::<Sealing>::open(env.config(Arc::new(held)))
        .await
        .unwrap();
    writer.append(sample_records(4..6)).await.unwrap();
    assert_eq!(replay_all(&writer, SeqId::FIRST).await.len(), 5);
    writer.close().await.unwrap();
    assert_eq!(
        listing(&env.outside()),
        before,
        "a write went behind the link"
    );
}

#[test]
fn a_path_outside_the_held_folder_or_a_linked_folder_inside_it_is_refused() {
    let env = Env::new();
    let storage = env.held();
    for path in [
        env.state().join("people.json"),
        env.outside().join("x"),
        env.log().join("..").join("people.json"),
    ] {
        let e = storage.create_new(&path).err().expect("refused");
        assert_eq!(e.kind(), std::io::ErrorKind::PermissionDenied, "{path:?}");
    }
    // A folder below is made, and used, through handles.
    let sub = env.log().join("quarantine");
    storage.create_dir_all(&sub).unwrap();
    storage.create_new(&sub.join("torn")).unwrap();
    assert!(sub.join("torn").is_file());
    assert!(kyubi_fs::owned_by(&sub, &account()).unwrap());
    // A folder below that is a link is never entered.
    let linked = env.log().join("linked");
    folder_link(&linked, &env.outside());
    let before = listing(&env.outside());
    assert!(storage.create_dir_all(&linked).is_err());
    assert!(storage.create_new(&linked.join("x")).is_err());
    assert!(storage.list_dir(&linked).is_err());
    assert_eq!(listing(&env.outside()), before);
}
