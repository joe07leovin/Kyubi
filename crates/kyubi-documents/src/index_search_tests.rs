use super::*;
use std::sync::Arc;

struct Fixed;
impl Embedder for Fixed {
    fn name(&self) -> &str {
        "fixture"
    }
    fn dims(&self) -> usize {
        1
    }
    fn embed(&self, _: &str) -> Vec<f32> {
        vec![1.0]
    }
}
fn fixture(n: u32) -> Index {
    let mut index = Index::new(&Settings::shipped().unwrap()).unwrap();
    index.embedder = Box::new(Fixed);
    for i in (0..n).rev() {
        index.passages.insert(
            (format!("v-{i:08}"), i, 0),
            ("passage ".repeat(128), vec![(i % 11) as f32]),
        );
    }
    index
}
fn reference(index: &Index, limit: usize) -> Vec<Hit> {
    let mut hits: Vec<_> = index
        .passages
        .iter()
        .map(|(key, (text, v))| Hit {
            version: key.0.clone(),
            page: key.1,
            text: text.clone(),
            score: v[0],
        })
        .filter(|h| h.score > 0.0)
        .collect();
    hits.sort_by(|a, b| b.score.total_cmp(&a.score));
    hits.truncate(limit);
    hits
}
#[test]
fn bounded_search_keeps_original_scores_ties_and_empty_results() {
    for size in [0, 17, 4096] {
        let index = fixture(size);
        for limit in [0, 1, 7, usize::MAX] {
            assert_eq!(index.search("anything", limit), reference(&index, limit));
        }
    }
}
#[test]
fn bounded_search_borrows_only_the_requested_winners_at_every_index_size() {
    for size in [16, 1024, 8192] {
        let index = fixture(size);
        let start = std::time::Instant::now();
        for _ in 0..20 {
            let ranked = index.ranked("question", 7);
            assert_eq!(ranked.len(), 7);
            assert_eq!(ranked.capacity(), 7);
            for hit in &ranked {
                let (text, _) = index.passages.get(hit.key).unwrap();
                assert_eq!(
                    hit.text.as_ptr(),
                    text.as_ptr(),
                    "candidates borrow, never clone text"
                );
            }
        }
        println!(
            "index={size} retained=7 queries=20 elapsed={:?}",
            start.elapsed()
        );
    }
}
#[test]
fn zero_result_budget_does_not_embed_or_scan() {
    struct Forbidden;
    impl Embedder for Forbidden {
        fn name(&self) -> &str {
            "fixture"
        }
        fn dims(&self) -> usize {
            1
        }
        fn embed(&self, _: &str) -> Vec<f32> {
            panic!("zero-budget query reached embedding")
        }
    }
    let mut index = fixture(100);
    index.embedder = Box::new(Forbidden);
    assert!(index.search("x", 0).is_empty());
    index.passages.clear();
    assert!(index.search("x", usize::MAX).is_empty());
}
#[test]
fn concurrent_bounded_queries_keep_the_same_winners() {
    let index = Arc::new(fixture(8192));
    let expected = reference(&index, 7);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            let index = &index;
            let expected = &expected;
            scope.spawn(move || {
                for _ in 0..20 {
                    assert_eq!(&index.search("x", 7), expected);
                }
            });
        }
    });
}
#[test]
fn document_search_budgets_are_positive_and_old_files_use_shipped_data() {
    let shipped = include_str!("../../../config/documents.toml");
    let own = Settings::parse(
        &shipped
            .replace("searches = 2", "searches = 1")
            .replace("search_bytes = 4096", "search_bytes = 12"),
    )
    .unwrap();
    let (calls, bytes) = own.search_budget().unwrap();
    assert_eq!((calls.get(), bytes.get()), (1, 12));
    for (key, value) in [("searches", "2"), ("search_bytes", "4096")] {
        assert!(
            Settings::parse(&shipped.replace(&format!("{key} = {value}"), &format!("{key} = 0")))
                .is_err()
        );
    }
    let old = shipped
        .replace("searches = 2", "")
        .replace("search_bytes = 4096", "");
    assert_eq!(
        Settings::parse(&old).unwrap().search_budget().unwrap(),
        Settings::shipped().unwrap().search_budget().unwrap()
    );
}
