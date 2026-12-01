//! The unused-file scan and the names it keeps (rules 14): work per commit stays bounded as the
//! archive ages, memory is a fixed size, and a named part is never removed.
use super::fake::{Clock, Faulty};
use super::*;
use crate::storage::Folder;

/// What one commit cost through the storage seam: listings, what they examined, chapter files
/// read and files removed.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Work {
    lists: u64,
    visited: u64,
    chapters: u64,
    removes: u64,
}

fn counted(seen: &std::sync::Arc<std::sync::Mutex<super::fake::Seen>>) -> Work {
    let s = seen.lock().unwrap();
    Work {
        lists: s.lists,
        visited: s.visited,
        chapters: s
            .reads
            .iter()
            .filter(|(n, _)| n.starts_with("v2/index/"))
            .count() as u64,
        removes: s.removes.len() as u64,
    }
}

fn since(now: Work, before: Work) -> Work {
    Work {
        lists: now.lists - before.lists,
        visited: now.visited - before.visited,
        chapters: now.chapters - before.chapters,
        removes: now.removes - before.removes,
    }
}

fn small_chapters(a: &mut Archive) {
    a.policy.chapter_positions = 64;
}

/// Deliver `envelopes` in batches of `size`, the work of every commit alongside.
async fn deliver_counting(
    a: &mut Archive,
    seen: &std::sync::Arc<std::sync::Mutex<super::fake::Seen>>,
    envelopes: &[Envelope],
    size: usize,
) -> Vec<Work> {
    let mut each = Vec::new();
    for chunk in envelopes.chunks(size) {
        let before = counted(seen);
        a.deliver(chunk).await.unwrap();
        each.push(since(counted(seen), before));
    }
    each
}

/// A commit lists and reads the same however old the archive is: after the scan of a small
/// archive and after the same archive grown tenfold, a commit between scans lists nothing and
/// reads no chapter; a due scan lists at most `max_list_pages` pages and examines at most
/// `max_walk_entries` directory entries (the page stops inside a folder when they are spent)
/// whatever the archive holds. What a scan page costs at each age is
/// `a_scan_page_reads_the_same_number_of_entries_at_any_archive_age`.
#[tokio::test]
async fn a_commit_lists_and_reads_the_same_however_old_the_archive_is() {
    let temp = tempfile::tempdir().unwrap();
    let store = Faulty::new(Folder::new(folder(temp.path())));
    let seen = store.seen.clone();
    let clock = Clock::default();
    let mut a = archive(store, clock.clone(), small_chapters);
    let envelopes = plain(6_400);
    let bounds = (
        a.policy.max_list_pages as u64,
        a.policy.max_walk_entries,
        a.policy.list_page_keys as u64,
        a.policy.sweep_chapters as u64,
    );
    let mut measured = Vec::new();
    for (from, to) in [(0, 400), (400, 6_400)] {
        let each = deliver_counting(&mut a, &seen, &envelopes[from..to], 64).await;
        // Between scans (the clock has not moved): nothing is listed, no chapter is read.
        let quiet = &each[each.len() - 4..];
        assert!(
            quiet.iter().all(|w| w.lists == 0 && w.chapters == 0),
            "{quiet:?}"
        );
        // Whenever a scan runs it stays within the bounds.
        for w in &each {
            assert!(w.lists <= bounds.0, "{w:?}");
            assert!(w.visited <= bounds.1, "{w:?}");
            assert!(w.chapters <= bounds.3, "{w:?}");
        }
        let last = quiet.last().unwrap();
        measured.push((last.lists, last.visited, last.chapters));
    }
    assert_eq!(measured[0], (0, 0, 0), "a quiet commit listed or read");
    assert_eq!(measured[0], measured[1], "the late commit cost more");
    // A scan is due again: it runs, within the bounds, and finds nothing to remove.
    *clock.0.lock().unwrap() += i64::try_from(a.policy.orphan_scan_s).unwrap() * 1000 + 1;
    // The chapters closed since the last scan are read a few a commit first, then it lists.
    let late = plain(7_400);
    let each = deliver_counting(&mut a, &seen, &late[6_400..], 64).await;
    assert!(each.iter().any(|w| w.lists >= 1), "no scan ran: {each:?}");
    for w in &each {
        assert!(w.lists <= bounds.0, "{w:?}");
        assert!(w.visited <= bounds.1, "{w:?}");
        assert!(w.chapters <= bounds.3, "{w:?}");
    }
    let m = manifest_of(&a).await;
    assert_eq!(m.counts.total(), Some(7_400));
    let (held, words) = rebuild(&folder(temp.path()), &[]);
    assert!(held, "{words}");
}

/// After a restart the closed chapters' names are read a bounded number of chapters per commit;
/// nothing is removed until all are read; then the debris of a killed writer is removed and no
/// named part is; the filter is its configured size however many parts there are.
#[tokio::test]
async fn after_a_restart_names_are_read_a_few_chapters_a_commit_and_only_then_is_anything_removed()
{
    let temp = tempfile::tempdir().unwrap();
    let dir = folder(temp.path());
    let envelopes = plain(8_000);
    let mut first = archive(Folder::new(dir.clone()), Clock::default(), small_chapters);
    run(&mut first, &envelopes[..7_000], 64).await;
    let chapters = manifest_of(&first).await.chapters.count;
    drop(first);
    let sweep = policy().unwrap().sweep_chapters as u64;
    assert!(
        chapters > 2 * sweep,
        "{chapters} chapters is too few for this test"
    );
    // The debris of a killed writer, and a file that is not a part.
    let stray = dir
        .join("v2/t=readings/w=0")
        .join(format!("{}.parquet", "b".repeat(64)));
    std::fs::create_dir_all(stray.parent().unwrap()).unwrap();
    std::fs::write(&stray, b"left by a killed writer").unwrap();
    let store = Faulty::new(Folder::new(dir.clone()));
    let seen = store.seen.clone();
    let mut b = archive(store, Clock::default(), small_chapters);
    assert_eq!(b.filter_bytes(), policy().unwrap().named_filter_bytes);
    let mut removed_at = None;
    let mut commits = 0;
    for chunk in envelopes[7_000..].chunks(10) {
        let before = counted(&seen);
        b.deliver(chunk).await.unwrap();
        let cost = since(counted(&seen), before);
        commits += 1;
        assert!(cost.chapters <= sweep, "{cost:?}");
        if !stray.exists() && removed_at.is_none() {
            removed_at = Some(commits);
        }
    }
    // The first commit read the first `sweep` chapters only: the stray was there at the end of
    // it, and it went once every chapter was read.
    let Some(removed_at) = removed_at else {
        panic!("the debris was never removed");
    };
    assert!(
        removed_at as u64 >= chapters.div_ceil(sweep),
        "removed after {removed_at} commits with {chapters} chapters"
    );
    assert_eq!(b.filter_bytes(), policy().unwrap().named_filter_bytes);
    let (held, words) = rebuild(&dir, &[]);
    assert!(held, "{words}");
}

/// A filter that is full keeps every file (the cost of a small filter is debris left, never a
/// named part removed; that it is reported is `files_a_full_filter_keeps_are_counted_and_reported`).
#[tokio::test]
async fn a_full_filter_keeps_files_it_cannot_tell_from_named_ones() {
    let temp = tempfile::tempdir().unwrap();
    let dir = folder(temp.path());
    let envelopes = plain(2_000);
    let mut first = archive(Folder::new(dir.clone()), Clock::default(), small_chapters);
    run(&mut first, &envelopes[..1_800], 64).await;
    drop(first);
    let stray = dir
        .join("v2/t=readings/w=0")
        .join(format!("{}.parquet", "c".repeat(64)));
    std::fs::create_dir_all(stray.parent().unwrap()).unwrap();
    std::fs::write(&stray, b"debris").unwrap();
    let mut b = archive(Folder::new(dir.clone()), Clock::default(), |a| {
        a.policy.chapter_positions = 64;
        a.policy.named_filter_bytes = 1;
    });
    run(&mut b, &envelopes[1_800..], 10).await;
    assert!(stray.exists(), "a file the filter holds was removed");
    let (held, words) = rebuild(&dir, &[]);
    assert!(held, "{words}");
}

/// Nothing is removed while the names are still being read: one chapter a commit, the first
/// commits find the debris and leave it.
#[tokio::test]
async fn a_filter_is_not_used_to_remove_files_while_it_is_being_built() {
    let temp = tempfile::tempdir().unwrap();
    let dir = folder(temp.path());
    let envelopes = plain(4_000);
    let mut first = archive(Folder::new(dir.clone()), Clock::default(), small_chapters);
    run(&mut first, &envelopes[..3_900], 64).await;
    drop(first);
    let stray = dir
        .join("v2/t=readings/w=0")
        .join(format!("{}.parquet", "d".repeat(64)));
    std::fs::create_dir_all(stray.parent().unwrap()).unwrap();
    std::fs::write(&stray, b"debris").unwrap();
    // One chapter read a commit: the first commit cannot have read them all.
    let mut b = archive(Folder::new(dir.clone()), Clock::default(), |a| {
        a.policy.chapter_positions = 64;
        a.policy.sweep_chapters = 1;
    });
    b.deliver(&envelopes[3_900..3_910]).await.unwrap();
    assert!(stray.exists(), "removed before the names were all read");
    run(&mut b, &envelopes[3_910..], 10).await;
    let (held, words) = rebuild(&dir, &[]);
    assert!(held, "{words}");
}

/// What one scan page costs does not grow with the archive: the same archive at a few hundred
/// positions and at several thousand (a table folder with a window folder every second, so the
/// folder a page walks is wider by a factor of fifteen) is scanned with a small page and a small
/// budget, and a commit's scan reads exactly the budgeted number of directory entries in both
/// (never one more because a folder is wider), in no more pages than configured. The entries are
/// counted where the filesystem hands them over (`CountingDirs`, under the store), not from what
/// the listing says it visited; the two must agree.
#[tokio::test]
async fn a_scan_page_reads_the_same_number_of_entries_at_any_archive_age() {
    let temp = tempfile::tempdir().unwrap();
    let dirs = super::fake::CountingDirs::default();
    let store = Faulty::new(Folder::with_dirs(
        folder(temp.path()),
        std::sync::Arc::new(dirs.clone()),
    ));
    let seen = store.seen.clone();
    let clock = Clock::default();
    let mut a = archive(store, clock.clone(), |a| {
        a.policy.chapter_positions = 64;
        a.policy.list_page_keys = 25;
        a.policy.max_list_pages = 3;
        a.policy.max_walk_entries = 60;
    });
    let envelopes = plain(6_600);
    let (pages, budget) = (a.policy.max_list_pages as u64, a.policy.max_walk_entries);
    let mut largest = Vec::new();
    for (growth, scan) in [((0, 400), (400, 600)), ((600, 6_400), (6_400, 6_600))] {
        deliver_counting(&mut a, &seen, &envelopes[growth.0..growth.1], 64).await;
        *clock.0.lock().unwrap() += i64::try_from(a.policy.orphan_scan_s).unwrap() * 1000 + 1;
        let mut commits = Vec::new();
        for chunk in envelopes[scan.0..scan.1].chunks(5) {
            let (listed, pulled) = (counted(&seen), dirs.entries());
            a.deliver(chunk).await.unwrap();
            let work = since(counted(&seen), listed);
            commits.push((work, dirs.entries() - pulled));
        }
        let scanning: Vec<&(Work, u64)> = commits.iter().filter(|(w, _)| w.lists > 0).collect();
        assert!(
            scanning.len() > 5,
            "the scan ran in too few commits: {commits:?}"
        );
        for (w, pulled) in &commits {
            assert!(w.lists <= pages, "{w:?}");
            assert!(
                *pulled <= budget,
                "{pulled} entries pulled from the filesystem in a commit: {w:?}"
            );
            assert_eq!(*pulled, w.visited, "the listing misreports what it read");
        }
        largest.push(scanning.iter().map(|(_, p)| *p).max().unwrap_or_default());
    }
    assert_eq!(
        largest,
        [budget, budget],
        "the cost of a scan commit is the configured budget at every age"
    );
}

/// What a filter keeps is reported: a filter sized for the archive keeps nothing it cannot
/// name, and one that has filled keeps files it cannot tell from named ones and says how many
/// (`orphans.kept_unknown`, in the manifest and in what `unused_files` reads), the stray among
/// them still on disk.
#[tokio::test]
async fn files_a_full_filter_keeps_are_counted_and_reported() {
    let temp = tempfile::tempdir().unwrap();
    let dir = folder(temp.path());
    let envelopes = plain(2_400);
    let mut first = archive(Folder::new(dir.clone()), Clock::default(), small_chapters);
    run(&mut first, &envelopes[..1_800], 64).await;
    drop(first);
    let stray = dir
        .join("v2/t=readings/w=0")
        .join(format!("{}.parquet", "e".repeat(64)));
    std::fs::create_dir_all(stray.parent().unwrap()).unwrap();
    std::fs::write(&stray, b"debris").unwrap();
    // Sized for the archive: the stray goes, and nothing is left unknown.
    let mut sized = archive(Folder::new(dir.clone()), Clock::default(), small_chapters);
    run(&mut sized, &envelopes[1_800..2_100], 10).await;
    assert!(!stray.exists(), "the debris was not removed");
    let found = manifest_of(&sized).await.orphans;
    assert_eq!(found.kept_unknown, 0, "{found:?}");
    drop(sized);
    // A filter of one byte holds every name: the stray is kept and the archive says so.
    std::fs::write(&stray, b"debris").unwrap();
    let mut full = archive(Folder::new(dir.clone()), Clock::default(), |a| {
        a.policy.chapter_positions = 64;
        a.policy.named_filter_bytes = 1;
    });
    run(&mut full, &envelopes[2_100..], 10).await;
    assert!(stray.exists(), "a file the filter holds was removed");
    let found = manifest_of(&full).await.orphans;
    assert!(
        found.kept_unknown >= 1,
        "kept files went unreported: {found:?}"
    );
    let (held, words) = rebuild(&dir, &[]);
    assert!(held, "{words}");
}

/// A part-shaped file no chapter names (debris a filter can mistake for a named part).
fn debris(dir: &std::path::Path, digit: char) -> std::path::PathBuf {
    let stray = dir
        .join("v2/t=readings/w=0")
        .join(format!("{}.parquet", digit.to_string().repeat(64)));
    std::fs::create_dir_all(stray.parent().unwrap()).unwrap();
    std::fs::write(&stray, b"debris").unwrap();
    stray
}

/// What a small filter reports is a floor on the unnamed files, never more: names it holds by
/// chance (a filter of a few bytes holds nearly every name) are counted as names, so a filter
/// that has filled does not report named parts as unknown files.
#[tokio::test]
async fn files_a_small_filter_reports_are_never_more_than_the_unnamed_files_there_are() {
    let temp = tempfile::tempdir().unwrap();
    let dir = folder(temp.path());
    let envelopes = plain(2_400);
    let mut first = archive(Folder::new(dir.clone()), Clock::default(), small_chapters);
    run(&mut first, &envelopes[..1_800], 64).await;
    drop(first);
    let strays: Vec<_> = ['1', '2', '3', '4', '5']
        .into_iter()
        .map(|d| debris(&dir, d))
        .collect();
    for (round, filter_bytes) in [1, 8, 64].into_iter().enumerate() {
        let mut small = archive(Folder::new(dir.clone()), Clock::default(), |a| {
            a.policy.chapter_positions = 64;
            a.policy.named_filter_bytes = filter_bytes;
        });
        let from = 1_800 + round * 200;
        run(&mut small, &envelopes[from..from + 200], 10).await;
        let found = manifest_of(&small).await.orphans;
        assert!(
            found.kept_unknown <= strays.len() as u64,
            "a {filter_bytes} byte filter reports {} unknown files of {}: {found:?}",
            found.kept_unknown,
            strays.len()
        );
        assert!(
            strays.iter().all(|s| s.exists()),
            "debris the filter holds was removed"
        );
    }
    let (held, words) = rebuild(&dir, &[]);
    assert!(held, "{words}");
}

/// A scan that loses its place mid-way (the writer restarted, or another listing began) begins
/// again at the prefix, and what its earlier pages counted is dropped: no file is counted twice,
/// so an archive with nothing unnamed in it reports none.
#[tokio::test]
async fn a_scan_that_loses_its_place_does_not_count_a_file_twice() {
    let temp = tempfile::tempdir().unwrap();
    let dir = folder(temp.path());
    let envelopes = plain(2_100);
    let mut first = archive(Folder::new(dir.clone()), Clock::default(), small_chapters);
    run(&mut first, &envelopes[..1_800], 64).await;
    drop(first);
    let store = Faulty::new(Folder::new(dir.clone()));
    let seen = store.seen.clone();
    let mut a = archive(store, Clock::default(), |a| {
        a.policy.chapter_positions = 64;
        a.policy.list_page_keys = 10;
        a.policy.max_list_pages = 1;
    });
    // The scan is part way through: its first page counted some files the filter holds.
    let mut at = 1_800;
    while a.held_so_far() == 0 {
        assert!(at < 1_900, "the scan counted nothing");
        run(&mut a, &envelopes[at..at + 4], 4).await;
        at += 4;
    }
    let counted = a.held_so_far();
    // The next page is asked for with a token the folder no longer holds: the scan begins again
    // at the prefix, and its first page is counted again in place of the one counted before.
    seen.lock().unwrap().drop_listing = true;
    run(&mut a, &envelopes[at..at + 4], 4).await;
    at += 4;
    assert!(
        !seen.lock().unwrap().drop_listing,
        "the scan never carried on"
    );
    assert_eq!(a.held_so_far(), counted, "a file was counted twice");
    // The scan ends: its summary is in the manifest of a later commit, with nothing unnamed.
    run(&mut a, &envelopes[at..], 4).await;
    let found = manifest_of(&a).await.orphans;
    assert_eq!(found.kept_unknown, 0, "a file was counted twice: {found:?}");
    assert_eq!(found.unreadable, 0, "{found:?}");
}

/// A folder the scan may not read is skipped and reported, and no delivery fails or waits for it:
/// every commit after it was planted still succeeds, the files around it are scanned, and the
/// manifest says how many folders were unreadable and why. `lock` makes the folder unreadable
/// (the real filesystem's refusal, or none when the seam refuses it) and gives back what
/// restores it; `seam` is the folder store's view of the filesystem.
async fn scan_goes_past_an_unreadable_folder(
    seam: Option<super::fake::CountingDirs>,
    lock: impl FnOnce(&std::path::Path) -> Box<dyn std::any::Any>,
) {
    let temp = tempfile::tempdir().unwrap();
    let dir = folder(temp.path());
    let envelopes = plain(2_000);
    let clock = Clock::default();
    let store = match seam {
        Some(seam) => Folder::with_dirs(dir.clone(), std::sync::Arc::new(seam)),
        None => Folder::new(dir.clone()),
    };
    let mut a = archive(store, clock.clone(), small_chapters);
    run(&mut a, &envelopes[..1_000], 64).await;
    let locked = dir.join("v2/t=readings/w=locked");
    std::fs::create_dir_all(&locked).unwrap();
    std::fs::write(locked.join("hidden"), b"x").unwrap();
    let _unlock = lock(&locked);
    let stray = debris(&dir, '6');
    *clock.0.lock().unwrap() += i64::try_from(a.policy.orphan_scan_s).unwrap() * 1000 + 1;
    // Every delivery succeeds (`run` fails the test otherwise), through a whole scan.
    run(&mut a, &envelopes[1_000..1_900], 10).await;
    run(&mut a, &envelopes[1_900..], 10).await;
    let found = manifest_of(&a).await.orphans;
    assert_eq!(found.unreadable, 1, "{found:?}");
    let why = found.unreadable_why.unwrap();
    assert!(why.contains("w=locked"), "{why}");
    assert!(why.len() <= a.policy.max_why_bytes);
    assert!(!stray.exists(), "the folders around it were not scanned");
}

/// The refusal is the seam's: made on every platform and for any user, root and administrators
/// included, so this never passes for want of a refusal.
#[tokio::test]
async fn an_unreadable_folder_is_reported_and_never_fails_a_delivery() {
    let seam = super::fake::CountingDirs::before_open(|name| {
        (name == "w=locked").then_some(std::io::ErrorKind::PermissionDenied)
    });
    scan_goes_past_an_unreadable_folder(Some(seam), |_| Box::new(())).await;
}

/// The same with a folder the real filesystem refuses (permission bits). They do not bind root,
/// so run as root this fails and says so, rather than passing without proving anything.
#[cfg(unix)]
#[tokio::test]
async fn a_folder_the_filesystem_refuses_is_reported_and_never_fails_a_delivery() {
    use std::os::unix::fs::PermissionsExt;
    struct Unlock(std::path::PathBuf);
    impl Drop for Unlock {
        fn drop(&mut self) {
            std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755)).ok();
        }
    }
    scan_goes_past_an_unreadable_folder(None, |locked| {
        std::fs::set_permissions(locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        let unlock = Unlock(locked.to_owned());
        assert!(
            std::fs::read_dir(locked).is_err(),
            "this test needs a user the permission bits bind; it is running as one they do not \
             (root): run it as an ordinary user"
        );
        Box::new(unlock)
    })
    .await;
}

/// A sweep that fails (the store cannot be listed) is reported with the next manifest and tried
/// again, and never fails a delivery.
#[tokio::test]
async fn a_failed_sweep_never_fails_a_delivery() {
    let temp = tempfile::tempdir().unwrap();
    let dir = folder(temp.path());
    let envelopes = plain(1_200);
    let store = Faulty::new(Folder::new(dir.clone()));
    let seen = store.seen.clone();
    let clock = Clock::default();
    let mut a = archive(store, clock.clone(), small_chapters);
    run(&mut a, &envelopes[..700], 64).await;
    let stray = debris(&dir, '7');
    *clock.0.lock().unwrap() += i64::try_from(a.policy.orphan_scan_s).unwrap() * 1000 + 1;
    seen.lock().unwrap().fail_lists = true;
    run(&mut a, &envelopes[700..1_000], 10).await;
    let found = manifest_of(&a).await.orphans;
    let why = found.sweep_failed.unwrap_or_default();
    assert!(why.contains("injected fault"), "{why}");
    assert!(stray.exists());
    // The store can be listed again: the sweep catches up and the report goes.
    seen.lock().unwrap().fail_lists = false;
    run(&mut a, &envelopes[1_000..], 10).await;
    let found = manifest_of(&a).await.orphans;
    assert_eq!(found.sweep_failed, None, "{found:?}");
    assert!(
        !stray.exists(),
        "the debris was not removed once it could be"
    );
}
