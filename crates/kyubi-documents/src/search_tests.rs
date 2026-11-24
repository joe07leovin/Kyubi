#![allow(clippy::unwrap_used)]
use super::*;
use std::num::NonZeroUsize;

/// The preceding stable full-sort behavior, kept only as an independent ranking oracle.
fn full_sort(snapshot: &SearchSnapshot, question: &str, limit: usize) -> Vec<Hit> {
    let query = snapshot.embedder.embed(question);
    let mut hits = Vec::new();
    for (version, rows) in &snapshot.indexed.documents {
        for ((page, _), (text, vector)) in rows.iter() {
            let score = vector.iter().zip(&query).map(|(a, b)| a * b).sum::<f32>();
            if score > 0.0 {
                hits.push(Hit {
                    version: version.clone(),
                    page: *page,
                    text: text.clone(),
                    score,
                });
            }
        }
    }
    hits.sort_by(|a, b| b.score.total_cmp(&a.score));
    hits.truncate(limit);
    hits
}

fn fixture(documents: usize) -> Index {
    let mut settings = Settings::shipped().unwrap();
    settings.dims = 16;
    let mut index = Index::new(&settings).unwrap();
    for document in (0..documents).rev() {
        index.add(
            &format!("{document:064}"),
            &[
                (3, "pressure alarm pump inspection".into()),
                (1, format!("pressure alarm pump inspection {document}")),
                (1, "pressure alarm pump inspection".into()),
                (2, "temperature normal valve service".into()),
            ],
        );
    }
    index
}

#[test]
fn bounded_winners_match_the_full_sort_including_stable_ties_at_several_index_sizes() {
    for documents in [1, 10, 100] {
        let index = fixture(documents);
        let snapshot = index.snapshot();
        for limit in [0, 1, 3, 50, 256] {
            let start = std::time::Instant::now();
            let actual = snapshot.search("pressure alarm pump", limit).unwrap();
            let elapsed = start.elapsed();
            let expected = full_sort(&snapshot, "pressure alarm pump", limit);
            assert_eq!(actual, expected, "{documents} documents, {limit} winners");
            assert!(actual.len() <= limit);
            for (actual, expected) in actual.iter().zip(&expected) {
                assert_eq!(actual.score.to_bits(), expected.score.to_bits());
            }
            eprintln!(
                "{} passages, {} winners, {:?}",
                index.len(),
                actual.len(),
                elapsed
            );
        }
    }
}

#[test]
fn snapshots_share_chunks_and_concurrent_readers_keep_their_exact_preceding_view() {
    let mut index = fixture(100);
    let before = index.snapshot();
    let expected = full_sort(&before, "pressure alarm pump", 3);
    let handles: Vec<_> = (0..8)
        .map(|_| {
            let snapshot = before.clone();
            assert!(Arc::ptr_eq(&snapshot.indexed, &before.indexed));
            std::thread::spawn(move || snapshot.search("pressure alarm pump", 3).unwrap())
        })
        .collect();
    index.add(
        "new-document",
        &[(1, "pressure alarm pump inspection".into())],
    );
    let after = index.snapshot();
    assert!(!Arc::ptr_eq(&before.indexed, &after.indexed));
    for (version, chunk) in &before.indexed.documents {
        assert!(
            Arc::ptr_eq(chunk, after.indexed.documents.get(version).unwrap()),
            "publication copied a preceding document's passages"
        );
    }
    for handle in handles {
        assert_eq!(handle.join().unwrap(), expected);
    }
    assert_eq!(before.search("pressure alarm pump", 3).unwrap(), expected);
    assert_eq!(after.indexed.len, before.indexed.len + 1);
}

struct Counted(std::sync::atomic::AtomicUsize);
impl Embedder for Counted {
    fn name(&self) -> &str {
        "counted-fixture"
    }
    fn dims(&self) -> usize {
        16
    }
    fn embed(&self, _: &str) -> Vec<f32> {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        vec![0.0; 16]
    }
}

#[test]
fn each_captured_query_budget_refuses_before_embedding_or_partial_ranking() {
    let index = fixture(10);
    let counted = Arc::new(Counted(std::sync::atomic::AtomicUsize::new(0)));
    for kind in ["bytes", "results", "work"] {
        let mut snapshot = index.snapshot();
        snapshot.embedder = counted.clone();
        match kind {
            "bytes" => snapshot.policy.query_bytes = NonZeroUsize::MIN,
            "results" => snapshot.policy.results = NonZeroUsize::MIN,
            "work" => snapshot.policy.vector_ops = NonZeroUsize::MIN,
            _ => unreachable!(),
        }
        assert!(snapshot.search("pressure alarm pump", 3).is_err(), "{kind}");
    }
    assert_eq!(counted.0.load(std::sync::atomic::Ordering::SeqCst), 0);
}
