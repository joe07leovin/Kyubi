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

/// Deliver `positions` more records a few at a time with the clock past the scan period, so a
/// scan runs: what each commit cost through the storage seam.
async fn scan_costs(
    a: &mut Archive,
    seen: &std::sync::Arc<std::sync::Mutex<super::fake::Seen>>,
    clock: &Clock,
    envelopes: &[Envelope],
) -> Vec<Work> {
    *clock.0.lock().unwrap() += i64::try_from(a.policy.orphan_scan_s).unwrap() * 1000 + 1;
    deliver_counting(a, seen, envelopes, 5).await
}

/// What one scan page costs does not grow with the archive: the same archive at a few hundred
/// positions and at several thousand (a table folder with a window folder every second, so the
/// folder a page walks is wider by a factor of fifteen) is scanned with a small page and a small
/// budget, and a commit's scan reads exactly the budgeted number of directory entries in both
/// (never one more because a folder is wider), in no more pages than configured. The budget is
/// the bound that stops a page, so the largest commit at each age is the bound itself.
#[tokio::test]
async fn a_scan_page_reads_the_same_number_of_entries_at_any_archive_age() {
    let temp = tempfile::tempdir().unwrap();
    let store = Faulty::new(Folder::new(folder(temp.path())));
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
        let each = scan_costs(&mut a, &seen, &clock, &envelopes[scan.0..scan.1]).await;
        let scanning: Vec<&Work> = each.iter().filter(|w| w.lists > 0).collect();
        assert!(
            scanning.len() > 5,
            "the scan ran in too few commits: {each:?}"
        );
        for w in &each {
            assert!(w.lists <= pages, "{w:?}");
            assert!(
                w.visited <= budget,
                "{} entries read in a commit: {w:?}",
                w.visited
            );
        }
        largest.push(scanning.iter().map(|w| w.visited).max().unwrap_or_default());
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
