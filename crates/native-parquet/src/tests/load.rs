//! Load: work per batch stays bounded as the archive grows (counted through the storage seam),
//! the manifest stays flat, and every position has its ledger row and raw copy.
use super::fake::{Clock, Faulty, Memory};
use super::*;
use crate::manifest::MANIFEST;

/// One-record batches on a bucket: bytes written per batch are the batch's (one new part per
/// touched table, ledger and raw included, and the manifest bounded by the open chapter),
/// never ∝ `file_bytes` or the archive; no existing part is read or overwritten; bytes stored
/// grow linearly in records; the open chapter never lists more than `chapter_positions` ×
/// touched tables parts.
#[tokio::test]
async fn one_record_batches_on_a_bucket_cost_the_batch_not_the_archive() {
    let chapter = 64;
    let mut per_record = Vec::new();
    let mut worst = Vec::new();
    for n in [1_000usize, 10_000] {
        let envelopes = mixed(n);
        let memory = Memory::default();
        let store = Faulty::new(memory.clone());
        let seen = store.seen.clone();
        let mut a = archive(store, Clock::default(), |a| {
            a.policy.chapter_positions = chapter
        });
        let mut most = 0u64;
        for e in &envelopes {
            let before = seen.lock().unwrap().writes.iter().map(|w| w.1).sum::<u64>();
            a.deliver(std::slice::from_ref(e)).await.unwrap();
            let after = seen.lock().unwrap().writes.iter().map(|w| w.1).sum::<u64>();
            most = most.max(after - before);
            let m_parts = seen.lock().unwrap().writes.len();
            assert!(m_parts > 0);
        }
        {
            let s = seen.lock().unwrap();
            let part_reads = s
                .reads
                .iter()
                .filter(|(n, _)| crate::manifest::part_path(n, 48).is_some())
                .count();
            assert_eq!(part_reads, 0, "an existing part was read");
            let mut names: Vec<&String> = s
                .writes
                .iter()
                .map(|w| &w.0)
                .filter(|n| crate::manifest::part_path(n, 48).is_some())
                .collect();
            let total = names.len();
            names.sort();
            names.dedup();
            assert_eq!(names.len(), total, "a part was written twice");
        }
        let m = manifest_of(&a).await;
        assert!(m.open.parts.len() as u64 <= chapter * 5);
        assert_eq!(m.counts.total(), Some(n as u64));
        let stored: u64 = memory
            .names()
            .iter()
            .filter(|n| n.as_str() != MANIFEST)
            .map(|n| memory.bytes(n).unwrap().len() as u64)
            .sum();
        per_record.push(stored as f64 / n as f64);
        worst.push(most);
        println!(
            "{n} one-record batches: {:.0} bytes stored per record, at most {most} bytes written per batch",
            stored as f64 / n as f64
        );
    }
    // Flat: the worst batch at 10k is the worst at 1k (the open chapter bounds the manifest),
    // and bytes per record stay within a fixed band.
    assert!(worst[1] <= worst[0] * 11 / 10, "{worst:?}");
    assert!(
        (per_record[1] / per_record[0] - 1.0).abs() < 0.1,
        "{per_record:?}"
    );
}

/// One-record batches on a folder rewrite the active parts: bytes written per batch are
/// bounded by `file_bytes` per touched table plus the manifest, never by the archive; reported
/// per record so the shipped `file_bytes` is set from what keeps up with the package's rate.
#[tokio::test]
async fn one_record_batches_on_a_folder_are_bounded_by_the_file_size() {
    let temp = tempfile::tempdir().unwrap();
    let envelopes = mixed(3_000);
    let store = Faulty::new(crate::storage::Folder::new(folder(temp.path())));
    let seen = store.seen.clone();
    let file_bytes = policy().unwrap().min_file_bytes * 2;
    let mut a = archive(store, Clock::default(), |a| {
        a.config.file_bytes = file_bytes
    });
    let started = std::time::Instant::now();
    let mut most = 0u64;
    for e in &envelopes {
        let before = seen.lock().unwrap().writes.iter().map(|w| w.1).sum::<u64>();
        a.deliver(std::slice::from_ref(e)).await.unwrap();
        let after = seen.lock().unwrap().writes.iter().map(|w| w.1).sum::<u64>();
        most = most.max(after - before);
    }
    let total: u64 = seen.lock().unwrap().writes.iter().map(|w| w.1).sum();
    let manifest = policy().unwrap().max_manifest_bytes as u64;
    assert!(most <= 5 * file_bytes as u64 + manifest, "{most}");
    println!(
        "folder, file_bytes {file_bytes}: {} bytes written per record, at most {most} per batch, {:.0} records/s",
        total / envelopes.len() as u64,
        envelopes.len() as f64 / started.elapsed().as_secs_f64()
    );
    let (held, words) = rebuild(&folder(temp.path()), &[]);
    assert!(held, "{words}");
}

/// Many positions of every kind over many windows, the package's batch size, parts rolling
/// on a small file size: per-batch bytes read and written stay within a fixed bound as the
/// archive grows (work ∝ batch + active parts), the manifest stays flat after the first
/// chapters, and ledger and raw counts equal positions.
#[tokio::test]
async fn a_growing_archive_costs_each_batch_the_same() {
    let n = 30_000;
    let batch = delivery().unwrap().batch_records.get();
    let envelopes = mixed(n);
    let temp = tempfile::tempdir().unwrap();
    let store = Faulty::new(crate::storage::Folder::new(folder(temp.path())));
    let seen = store.seen.clone();
    let mut a = archive(store, Clock::default(), |a| {
        a.config.file_bytes = policy().unwrap().min_file_bytes;
        a.policy.chapter_positions = 4096;
    });
    let mut cost = Vec::new();
    let mut manifests = Vec::new();
    for chunk in envelopes.chunks(batch) {
        let (r0, w0) = totals(&seen);
        a.deliver(chunk).await.unwrap();
        let (r1, w1) = totals(&seen);
        cost.push((r1 - r0) + (w1 - w0));
        manifests.push(
            std::fs::metadata(folder(temp.path()).join(MANIFEST))
                .unwrap()
                .len(),
        );
    }
    let tenth = cost.len() / 10;
    let early = cost[tenth..2 * tenth].iter().max().unwrap();
    let late = cost[cost.len() - tenth..].iter().max().unwrap();
    assert!(late <= &(early * 3 / 2), "early {early}, late {late}");
    let early_m = manifests[tenth..2 * tenth].iter().max().unwrap();
    let late_m = manifests[manifests.len() - tenth..].iter().max().unwrap();
    assert!(
        late_m <= &(early_m * 3 / 2),
        "manifest grew: {early_m} -> {late_m}"
    );
    let m = manifest_of(&a).await;
    assert_eq!(m.counts.total(), Some(n as u64));
    println!(
        "{n} positions: at most {early} then {late} bytes per batch, manifest {early_m} then {late_m} bytes"
    );
    let (held, words) = rebuild(&folder(temp.path()), &[]);
    assert!(held, "{words}");
    assert!(words.contains(&format!("\"positions\": {n}")), "{words}");
}

fn totals(seen: &std::sync::Arc<std::sync::Mutex<fake::Seen>>) -> (u64, u64) {
    let s = seen.lock().unwrap();
    (
        s.reads.iter().map(|r| r.1).sum(),
        s.writes.iter().map(|w| w.1).sum(),
    )
}
